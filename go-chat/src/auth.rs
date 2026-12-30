pub use crate::google::Google;
use crate::{App, google::Identity, id};
use axum::{
    Extension,
    extract::{Query, Request, State},
    http::{Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use riverqueue::database::begin_sqlite_write;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

const UNAVAILABLE: StatusCode = StatusCode::SERVICE_UNAVAILABLE;
const DENIED: StatusCode = StatusCode::FORBIDDEN;

impl Google {
    fn cookie_name(&self, name: &str) -> String {
        if self.origin.starts_with("https://") {
            format!("__Host-{name}")
        } else {
            name.into()
        }
    }
    fn cookie(&self, name: &str, value: String, seconds: i64) -> Cookie<'static> {
        Cookie::build((self.cookie_name(name), value))
            .http_only(true)
            .secure(self.origin.starts_with("https://"))
            .same_site(SameSite::Lax)
            .path("/")
            .max_age(time::Duration::seconds(seconds))
            .build()
    }
}
pub fn digest(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value))
}
pub async fn login(State(app): State<App>, jar: CookieJar) -> Result<Response, StatusCode> {
    let cfg = &app.google;
    if !cfg.configured() {
        return Ok((UNAVAILABLE, "Google sign-in awaits server configuration.").into_response());
    }
    let (url, state, nonce, verifier) = cfg.authorize().await.map_err(|_| UNAVAILABLE)?;
    let browser = id();
    sqlx::query("INSERT INTO login_attempts VALUES (?,?,?,?,unixepoch()+600)")
        .bind(digest(&state))
        .bind(digest(&browser))
        .bind(nonce)
        .bind(verifier)
        .execute(&app.pool)
        .await
        .map_err(|_| UNAVAILABLE)?;
    Ok((
        jar.add(cfg.cookie("oauth", browser, 600)),
        Redirect::to(url.as_str()),
    )
        .into_response())
}
#[derive(Deserialize)]
pub struct Callback {
    state: String,
    code: Option<String>,
}
pub async fn callback(
    State(app): State<App>,
    jar: CookieJar,
    Query(params): Query<Callback>,
) -> Result<Response, StatusCode> {
    let cfg = &app.google;
    if !cfg.configured() {
        return Err(DENIED);
    }
    let cookie = jar.get(&cfg.cookie_name("oauth")).ok_or(DENIED)?;
    // Consume state once and only from the browser that initiated this flow.
    let (nonce,verifier):(String,String)=sqlx::query_as("DELETE FROM login_attempts WHERE state=? AND browser=? AND expires>unixepoch() RETURNING nonce,verifier")
        .bind(digest(&params.state)).bind(digest(cookie.value()))
        .fetch_optional(&app.pool).await.map_err(|_|UNAVAILABLE)?.ok_or(DENIED)?;
    let jar = jar.add(cfg.cookie("oauth", String::new(), 0));
    let Some(code) = params.code else {
        return Ok((jar, Redirect::to("/?login=cancelled")).into_response());
    };
    // Never log responses or token verification errors. They can contain credentials.
    let Ok(user) = cfg.verify(code, nonce, verifier).await else {
        return Ok((jar, Redirect::to("/?login=failed")).into_response());
    };
    let previous = jar
        .get(&cfg.cookie_name("session"))
        .map(|c| digest(c.value()));
    let Some(session) = sign_in(&app.pool, &user, previous)
        .await
        .map_err(|_| UNAVAILABLE)?
    else {
        return Ok((
            jar.add(cfg.cookie("session", String::new(), 0)),
            Redirect::to("/?login=denied"),
        )
            .into_response());
    };
    Ok((
        jar.add(cfg.cookie("session", session, 2592000)),
        Redirect::to("/"),
    )
        .into_response())
}
pub const OWNER: &str = "owner";

pub async fn setup(pool: &SqlitePool, email: &str) -> anyhow::Result<()> {
    let mut tx = begin_sqlite_write(pool).await?;
    sqlx::query("INSERT INTO accounts(id,email,profile) VALUES('owner',?,'owner') ON CONFLICT(id) DO NOTHING")
        .bind(email).execute(&mut *tx).await?;
    let pinned: String = sqlx::query_scalar("SELECT email FROM accounts WHERE id='owner'")
        .fetch_one(&mut *tx)
        .await?;
    anyhow::ensure!(
        pinned == email,
        "CHAT_OWNER differs from the owner of this database"
    );
    // Upgrade the original single-user database. Old email-based sessions expire
    // here so the first login can bind the actual Google subject.
    sqlx::query("DELETE FROM sessions WHERE owner=?")
        .bind(email)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE chats SET owner='owner' WHERE owner=?")
        .bind(email)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE files SET owner='owner' WHERE owner=?")
        .bind(email)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

// Google is authoritative for Gmail and hosted Workspace mailboxes. Require
// both a verified address and its immutable subject, even after re-invitation.
pub async fn sign_in(
    pool: &SqlitePool,
    user: &Identity,
    previous: Option<String>,
) -> anyhow::Result<Option<String>> {
    let email = user.email.to_ascii_lowercase();
    let sub = user.sub.as_str();
    // A verified Google account selection replaces the identity in this browser,
    // even when the new address has no invitation. Leave other devices alone.
    let mut tx = begin_sqlite_write(pool).await?;
    if let Some(previous) = previous {
        sqlx::query("DELETE FROM sessions WHERE digest=?")
            .bind(previous)
            .execute(&mut *tx)
            .await?;
    }
    if !user.email_verified
        || !sub.is_ascii()
        || sub.is_empty()
        || sub.len() > 255
        || !(email.ends_with("@gmail.com") || user.hd.as_deref().is_some_and(|h| !h.is_empty()))
    {
        tx.commit().await?;
        return Ok(None);
    }
    let account: Option<String> = sqlx::query_scalar("UPDATE accounts SET google_sub=? WHERE email=? AND allowed=1 AND (google_sub IS NULL OR google_sub=?) AND NOT EXISTS (SELECT 1 FROM accounts WHERE google_sub=? AND email<>?) RETURNING id")
        .bind(sub).bind(&email).bind(sub).bind(sub).bind(&email)
        .fetch_optional(&mut *tx).await?;
    let Some(account) = account else {
        tx.commit().await?;
        return Ok(None);
    };
    let session = format!("{}{}", id(), id());
    sqlx::query("INSERT INTO sessions VALUES(?,?,unixepoch()+2592000)")
        .bind(digest(&session))
        .bind(account)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(session))
}

#[derive(Clone)]
pub struct Session {
    pub id: String,
    pub email: String,
    pub profile: Option<String>,
    pub hash: String,
}
impl Session {
    pub fn admin(&self) -> bool {
        self.id == OWNER
    }
    pub async fn active(&self, pool: &SqlitePool) -> bool {
        matches!(lookup(pool,self.hash.clone()).await,Ok(Some(s)) if s.id==self.id)
    }
}
async fn lookup(pool: &SqlitePool, hash: String) -> Result<Option<Session>, sqlx::Error> {
    let row: Option<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT a.id,a.email,a.profile FROM sessions s JOIN accounts a ON a.id=s.owner
         WHERE s.digest=? AND s.expires>unixepoch() AND a.allowed=1 AND a.google_sub IS NOT NULL",
    )
    .bind(&hash)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(id, email, profile)| Session {
        id,
        email,
        profile,
        hash,
    }))
}

pub async fn guard(
    State(app): State<App>,
    jar: CookieJar,
    mut req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let write = !matches!(*req.method(), Method::GET | Method::HEAD);
    if write
        && req
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            != Some(&app.google.origin)
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let hash = digest(
        jar.get(&app.google.cookie_name("session"))
            .ok_or(StatusCode::UNAUTHORIZED)?
            .value(),
    );
    let user = lookup(&app.pool, hash)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    // Fail closed if another tab switched Google accounts while this page was open.
    let expected = req.headers().get("x-chat-account");
    if (write || expected.is_some())
        && expected.and_then(|h| h.to_str().ok()) != Some(user.id.as_str())
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    req.extensions_mut().insert(user);
    Ok(next.run(req).await)
}
pub async fn logout(
    State(app): State<App>,
    Extension(user): Extension<Session>,
    jar: CookieJar,
) -> Result<impl IntoResponse, StatusCode> {
    sqlx::query("DELETE FROM sessions WHERE digest=?")
        .bind(user.hash)
        .execute(&app.pool)
        .await
        .map_err(|_| UNAVAILABLE)?;
    Ok((
        jar.add(app.google.cookie("session", String::new(), 0)),
        StatusCode::NO_CONTENT,
    ))
}
pub async fn role<const ADMIN: bool>(
    Extension(user): Extension<Session>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if user.admin() != ADMIN {
        return Err(DENIED);
    }
    Ok(next.run(req).await)
}
