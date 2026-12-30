//! The production issuer is fixed. Only the local test provider uses a
//! different issuer. Discovery and signing keys never come from a request.
use anyhow::{Context, Result, ensure};
use openidconnect::{self as oidc, OAuth2TokenResponse, TokenResponse, core::*};
use serde::{Deserialize, Serialize};
use std::{
    env,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

// The standard CoreClient discards Google's extra hosted-domain claim. Retain
// it in the verified token so we can distinguish Workspace addresses.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Workspace {
    pub hd: Option<String>,
}
impl oidc::AdditionalClaims for Workspace {}
type Fields = oidc::IdTokenFields<
    Workspace,
    oidc::EmptyExtraTokenFields,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJwsSigningAlgorithm,
>;
type Client = oidc::Client<
    Workspace,
    CoreAuthDisplay,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJsonWebKey,
    CoreAuthPrompt,
    oidc::StandardErrorResponse<CoreErrorResponseType>,
    oidc::StandardTokenResponse<Fields, CoreTokenType>,
    CoreTokenIntrospectionResponse,
    CoreRevocableToken,
    CoreRevocationErrorResponse,
    oidc::EndpointSet,
    oidc::EndpointNotSet,
    oidc::EndpointNotSet,
    oidc::EndpointNotSet,
    oidc::EndpointMaybeSet,
    oidc::EndpointMaybeSet,
>;

#[derive(Clone)]
pub struct Identity {
    pub sub: String,
    pub email: String,
    pub email_verified: bool,
    pub hd: Option<String>,
}
pub struct Google {
    pub origin: String,
    pub owner: String,
    client_id: String,
    secret: String,
    issuer: String,
    http: reqwest::Client,
    cached: Mutex<Option<(Instant, Arc<Client>)>>,
}
impl Google {
    pub fn load() -> Result<Self> {
        let origin = env::var("CHAT_ORIGIN")?.trim_end_matches('/').to_owned();
        let url = url::Url::parse(&origin)?;
        ensure!(
            url.origin().ascii_serialization() == origin
                && (url.scheme() == "https"
                    || (url.scheme() == "http" && url.host_str() == Some("127.0.0.1"))),
            "Use a canonical HTTPS origin or local loopback"
        );
        let owner = env::var("CHAT_OWNER")?.trim().to_ascii_lowercase();
        ensure!(owner.contains('@'), "Set the owner's Google address");
        Self::new(
            origin,
            owner,
            env::var("GOOGLE_CLIENT_ID").unwrap_or_default(),
            env::var("GOOGLE_CLIENT_SECRET").unwrap_or_default(),
            "https://accounts.google.com".into(),
        )
    }
    fn new(
        origin: String,
        owner: String,
        client_id: String,
        secret: String,
        issuer: String,
    ) -> Result<Self> {
        Ok(Self {
            origin,
            owner,
            client_id,
            secret,
            issuer,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(12))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            cached: Mutex::new(None),
        })
    }
    #[cfg(test)]
    pub fn fixture(origin: &str) -> Self {
        Self::new(
            origin.into(),
            "alex@example.org".into(),
            "test".into(),
            "test".into(),
            origin.into(),
        )
        .unwrap()
    }
    pub fn configured(&self) -> bool {
        !self.client_id.is_empty() && !self.secret.is_empty()
    }
    async fn client(&self) -> Result<Arc<Client>> {
        let mut cached = self.cached.lock().await;
        if let Some((when, client)) = &*cached
            && when.elapsed() < Duration::from_secs(300)
        {
            return Ok(client.clone());
        }
        let metadata = CoreProviderMetadata::discover_async(
            oidc::IssuerUrl::new(self.issuer.clone())?,
            &self.http,
        )
        .await?;
        let client = Client::from_provider_metadata(
            metadata,
            oidc::ClientId::new(self.client_id.clone()),
            Some(oidc::ClientSecret::new(self.secret.clone())),
        )
        .set_auth_type(oidc::AuthType::RequestBody)
        .set_redirect_uri(oidc::RedirectUrl::new(format!(
            "{}/auth/callback",
            self.origin
        ))?);
        let client = Arc::new(client);
        *cached = Some((Instant::now(), client.clone()));
        Ok(client)
    }
    pub async fn authorize(&self) -> Result<(url::Url, String, String, String)> {
        let client = self.client().await?;
        let (challenge, verifier) = oidc::PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                oidc::CsrfToken::new_random,
                oidc::Nonce::new_random,
            )
            .set_pkce_challenge(challenge)
            .add_scope(oidc::Scope::new("email".into()))
            .add_prompt(CoreAuthPrompt::SelectAccount)
            .url();
        Ok((
            url,
            state.secret().to_owned(),
            nonce.secret().to_owned(),
            verifier.secret().to_owned(),
        ))
    }
    pub async fn verify(&self, code: String, nonce: String, verifier: String) -> Result<Identity> {
        let client = self.client().await?;
        let response = client
            .exchange_code(oidc::AuthorizationCode::new(code))?
            .set_pkce_verifier(oidc::PkceCodeVerifier::new(verifier))
            .request_async(&self.http)
            .await?;
        let token = response.id_token().context("Missing ID token")?;
        let verifier = client
            .id_token_verifier()
            .set_allowed_algs([CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256]);
        let claims = token.claims(&verifier, &oidc::Nonce::new(nonce))?;
        if let Some(expected) = claims.access_token_hash() {
            let hash = oidc::AccessTokenHash::from_token(
                response.access_token(),
                token.signing_alg()?,
                token.signing_key(&verifier)?,
            )?;
            ensure!(
                hash == *expected,
                "Access token does not match the signed claims"
            );
        }
        ensure!(
            claims
                .authorized_party()
                .is_none_or(|a| a.as_str() == self.client_id),
            "Unexpected authorized party"
        );
        Ok(Identity {
            sub: claims.subject().as_str().into(),
            email: claims.email().context("Missing email")?.as_str().into(),
            email_verified: claims.email_verified() == Some(true),
            hd: claims.additional_claims().hd.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "fetches Google's public discovery document and signing keys"]
    async fn google_discovery() -> Result<()> {
        let cfg = Google::new(
            "https://chat.example.org".into(),
            "user@gmail.com".into(),
            "test".into(),
            "test".into(),
            "https://accounts.google.com".into(),
        )?;
        let (url, _, _, _) = cfg.authorize().await?;
        assert_eq!(url.host_str(), Some("accounts.google.com"));
        let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(params["scope"], "openid email");
        assert_eq!(
            params["redirect_uri"],
            "https://chat.example.org/auth/callback"
        );
        assert_eq!(params["code_challenge_method"], "S256");
        Ok(())
    }
}
