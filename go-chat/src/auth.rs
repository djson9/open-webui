use crate::{App, id};
use axum::{
    extract::{Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{env, time::Duration};

#[derive(Clone)]
pub struct Google {
    pub origin: String,
    pub owner: String,
    pub client_id: String,
    pub secret: String,
    pub authorize: String,
    pub token: String,
    pub info: String,
}
impl Google {
    pub fn load() -> anyhow::Result<Self> {
        let origin = env::var("CHAT_ORIGIN")?.trim_end_matches('/').to_owned();
        let url = url::Url::parse(&origin)?;
        anyhow::ensure!(
            url.origin().ascii_serialization() == origin
                && (url.scheme() == "https" || url.host_str() == Some("127.0.0.1")),
            "Use a canonical HTTPS origin or local loopback"
        );
        let owner = env::var("CHAT_OWNER")?.trim().to_lowercase();
        anyhow::ensure!(owner.contains('@'), "Set the owner's Google address");
        Ok(Self {
            origin,
            owner,
            client_id: env::var("GOOGLE_CLIENT_ID").unwrap_or_default(),
            secret: env::var("GOOGLE_CLIENT_SECRET").unwrap_or_default(),
            authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            info: "https://openidconnect.googleapis.com/v1/userinfo".into(),
        })
    }
    fn cookie(&self, name: &str, value: &str, seconds: u64) -> String {
        let secure = if self.origin.starts_with("https://") {
            "; Secure"
        } else {
            ""
        };
        format!("{name}={value}; HttpOnly; Path=/; SameSite=Lax; Max-Age={seconds}{secure}")
    }
    pub fn configured(&self) -> bool {
        !self.client_id.is_empty() && !self.secret.is_empty()
    }
    fn callback(&self) -> String {
        format!("{}/auth/callback", self.origin)
    }
}
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}
pub fn digest(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value))
}
pub async fn login(State(app): State<App>) -> Response {
    let cfg = &app.google;
    if !cfg.configured() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "Google sign-in awaits server configuration.",
        )
            .into_response();
    }
    let state = id();
    let verifier = format!("{}{}", id(), id());
    let mut url = url::Url::parse(&cfg.authorize).unwrap();
    url.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("client_id", &cfg.client_id),
        ("scope", "openid email profile"),
        ("redirect_uri", &cfg.callback()),
        ("state", &state),
        ("code_challenge", &digest(&verifier)),
        ("code_challenge_method", "S256"),
    ]);
    (
        [(
            header::SET_COOKIE,
            cfg.cookie("oauth", &format!("{state}.{verifier}"), 600),
        )],
        Redirect::to(url.as_str()),
    )
        .into_response()
}
#[derive(Deserialize)]
pub struct Callback {
    state: String,
    code: String,
}
pub async fn callback(
    State(app): State<App>,
    headers: HeaderMap,
    Query(params): Query<Callback>,
) -> Result<Response, StatusCode> {
    let cfg = &app.google;
    let denied = StatusCode::FORBIDDEN;
    let (state, verifier) = cookie(&headers, "oauth")
        .and_then(|v| v.split_once('.'))
        .ok_or(denied)?;
    if !cfg.configured() || params.state != state || state.is_empty() {
        return Err(denied);
    }
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| denied)?;
    let token: Value = http
        .post(&cfg.token)
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &cfg.client_id),
            ("client_secret", &cfg.secret),
            ("code", &params.code),
            ("redirect_uri", &cfg.callback()),
            ("code_verifier", verifier),
        ])
        .send()
        .await
        .and_then(|v| v.error_for_status())
        .map_err(|_| denied)?
        .json()
        .await
        .map_err(|_| denied)?;
    let user: Value = http
        .get(&cfg.info)
        .bearer_auth(token["access_token"].as_str().ok_or(denied)?)
        .send()
        .await
        .and_then(|v| v.error_for_status())
        .map_err(|_| denied)?
        .json()
        .await
        .map_err(|_| denied)?;
    if user["email_verified"] != true
        || !user["email"]
            .as_str()
            .is_some_and(|v| v.eq_ignore_ascii_case(&cfg.owner))
    {
        return Err(denied);
    }
    let session = format!("{}{}", id(), id());
    sqlx::query("INSERT INTO sessions VALUES(?,?,unixepoch()+2592000)")
        .bind(digest(&session))
        .bind(&cfg.owner)
        .execute(&app.pool)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((
        axum::response::AppendHeaders([
            (header::SET_COOKIE, cfg.cookie("session", &session, 2592000)),
            (header::SET_COOKIE, cfg.cookie("oauth", "", 0)),
        ]),
        Redirect::to("/"),
    )
        .into_response())
}
pub async fn guard(
    State(app): State<App>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if req.method() != "GET"
        && req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            != Some(&app.google.origin)
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let hash = digest(cookie(req.headers(), "session").ok_or(StatusCode::UNAUTHORIZED)?);
    let user: Option<String> =
        sqlx::query_scalar("SELECT owner FROM sessions WHERE digest=? AND expires>unixepoch()")
            .bind(&hash)
            .fetch_optional(&app.pool)
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if user.as_ref() != Some(&app.google.owner) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if req.uri().path() == "/api/logout" && req.method() == "POST" {
        sqlx::query("DELETE FROM sessions WHERE digest=?")
            .bind(hash)
            .execute(&app.pool)
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        return Ok((
            [(header::SET_COOKIE, app.google.cookie("session", "", 0))],
            StatusCode::NO_CONTENT,
        )
            .into_response());
    }
    Ok(next.run(req).await)
}
