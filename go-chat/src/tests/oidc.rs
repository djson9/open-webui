//! Loopback-only signed identity provider. Uses an ephemeral signing key on
//! every run so no private key material lives in this repository.
use crate::{App, api, auth, google};
use anyhow::{Result, ensure};
use axum::{
    Form, Json, Router,
    extract::Query,
    http::HeaderMap,
    response::Redirect,
    routing::{get, post},
};
use openidconnect::{IdToken, PrivateSigningKey, core::*};
use serde_json::json;
use std::{
    collections::HashMap,
    process::Command,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

type Token = IdToken<
    google::Workspace,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJwsSigningAlgorithm,
>;
type Params = HashMap<String, String>;

fn test_key() -> Result<CoreRsaPrivateSigningKey> {
    let output = Command::new("openssl")
        .args(["genrsa", "-traditional", "2048"])
        .output()?;
    ensure!(
        output.status.success(),
        "Use OpenSSL 3+ on PATH to run OIDC tests"
    );
    CoreRsaPrivateSigningKey::from_pem(std::str::from_utf8(&output.stdout)?, None)
        .map_err(anyhow::Error::msg)
}

async fn authorize(headers: HeaderMap, Query(q): Query<Params>) -> Redirect {
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["prompt"], "select_account");
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["scope"], "openid email");
    let choice = headers
        .get("cookie")
        .and_then(|h| h.to_str().ok())
        .and_then(|c| {
            c.split(';')
                .find_map(|p| p.trim().strip_prefix("fixture_user="))
        })
        .filter(|a| {
            matches!(
                *a,
                "blair"
                    | "chris"
                    | "devon"
                    | "bad-nonce"
                    | "bad-issuer"
                    | "bad-audience"
                    | "bad-signature"
                    | "bad-expiry"
                    | "unverified"
            )
        })
        .unwrap_or("alex");
    Redirect::to(&format!(
        "/auth/callback?code={choice}.{}.{}&state={}",
        q["nonce"], q["code_challenge"], q["state"]
    ))
}
pub fn router(app: App) -> Result<Router> {
    let origin = app.google.origin.clone();
    let signer = Arc::new(test_key()?);
    let public = signer.as_verification_key();
    let metadata = json!({
        "issuer":origin,"authorization_endpoint":format!("{origin}/oauth"),
        "token_endpoint":format!("{origin}/token"),"jwks_uri":format!("{origin}/keys"),
        "response_types_supported":["code"],"subject_types_supported":["public"],
        "id_token_signing_alg_values_supported":["RS256"]
    });
    Ok(api::router(app)
        .route("/.well-known/openid-configuration",get(async move ||Json(metadata)))
        .route("/keys",get(async move ||Json(json!({"keys":[public]}))))
        .route("/oauth",get(authorize))
        .route("/token",post(async move |Form(data):Form<Params>|{
            assert_eq!(data["client_id"],"test");
            assert_eq!(data["client_secret"],"test");
            assert_eq!(data["redirect_uri"],format!("{origin}/auth/callback"));
            let mut code=data["code"].split('.');
            let choice=code.next().unwrap();
            let nonce=code.next().unwrap();
            assert_eq!(code.next().unwrap(),auth::digest(&data["code_verifier"]));
            let account=match choice {"blair"|"chris"|"devon"=>choice,_=>"alex"};
            let now=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
            let claims=json!({
                "iss":if choice=="bad-issuer" {"https://other.example"} else {&origin},
                "sub":format!("test/{account}"),
                "aud":if choice=="bad-audience" {"different-app"}else{"test"},
                "email":format!("{account}@example.org"),
                "email_verified":choice!="unverified","hd":"example.org",
                "iat":now,"exp":if choice=="bad-expiry"{now-600}else{now+600},
                "nonce":if choice=="bad-nonce" {"other-nonce"}else{nonce}
            });
            let key=if choice=="bad-signature"{Arc::new(test_key().unwrap())}else{signer};
            let token=Token::new(serde_json::from_value(claims).unwrap(),&*key,
                CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,None,None).unwrap();
            Json(json!({"access_token":"fixture","token_type":"Bearer","expires_in":600,"id_token":token}))
        })))
}

#[tokio::test]
async fn callback_checks_signed_google_claims_and_consumes_state_once() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    let app = App::new(
        temp.path().join("test.db").to_str().unwrap(),
        super::provider(temp.path()),
        super::google(&origin),
    )
    .await?;
    let pool = app.pool.clone();
    let api = router(app)?;
    let task = tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    for (case, expected) in [
        ("bad-nonce", "/?login=failed"),
        ("bad-issuer", "/?login=failed"),
        ("bad-audience", "/?login=failed"),
        ("bad-signature", "/?login=failed"),
        ("bad-expiry", "/?login=failed"),
        ("unverified", "/?login=denied"),
        ("blair", "/?login=denied"),
        ("alex", "/"),
    ] {
        let start = http.get(format!("{origin}/auth/login")).send().await?;
        assert_eq!(start.status(), 303);
        let cookie = start.headers()["set-cookie"]
            .to_str()?
            .split(';')
            .next()
            .unwrap();
        let auth = http
            .get(start.headers()["location"].to_str()?)
            .header("cookie", format!("fixture_user={case}"))
            .send()
            .await?;
        let url = format!("{origin}{}", auth.headers()["location"].to_str()?);
        let other_browser = http
            .get(&url)
            .header("cookie", "oauth=other")
            .send()
            .await?;
        assert_eq!(other_browser.status(), 403);
        let cb = http.get(&url).header("cookie", cookie).send().await?;
        assert_eq!(cb.status(), 303, "{case}");
        assert_eq!(cb.headers()["location"], expected, "{case}");
        let replay = http.get(&url).header("cookie", cookie).send().await?;
        assert_eq!(replay.status(), 403, "{case}");
    }
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await?;
    assert_eq!(sessions, 1);
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM login_attempts")
        .fetch_one(&pool)
        .await?;
    assert_eq!(remaining, 0);
    task.abort();
    Ok(())
}
