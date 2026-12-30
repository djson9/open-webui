//! Only the site owner can manage invitations. Google sign-in is the only
//! account flow exposed to browsers.
use crate::{
    App,
    api::Api,
    auth::Session,
    id,
    store::{self, Chat},
};
use anyhow::Context;
use axum::{
    Extension, Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use garde::Validate;
use riverqueue::database::begin_sqlite_write;
use serde::Deserialize;
use serde_json::{Value, json};

pub async fn me(Extension(s): Extension<Session>) -> Json<Value> {
    Json(json!({"id":s.id,"email":s.email,"admin":s.admin()}))
}

pub async fn list(State(a): State<App>) -> Api<Response> {
    let members:Vec<(String,bool)>=sqlx::query_as("SELECT email,google_sub IS NOT NULL FROM accounts WHERE allowed=1 AND id<>'owner' ORDER BY email")
        .fetch_all(&a.pool).await?;
    Ok(Json(
        members
            .into_iter()
            .map(|(email, joined)| json!({"email":email,"joined":joined}))
            .collect::<Vec<_>>(),
    )
    .into_response())
}

#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct Access {
    #[garde(email, length(bytes, max = 254))]
    email: String,
    #[garde(skip)]
    allow: bool,
}

pub async fn manage(
    State(a): State<App>,
    Extension(s): Extension<Session>,
    Json(mut request): Json<Access>,
) -> Api<Response> {
    request.email = request.email.trim().to_ascii_lowercase();
    request
        .validate()
        .context("Enter a valid Google email address.")?;
    let email = request.email;
    if email == s.email {
        return Ok((
            StatusCode::BAD_REQUEST,
            "The owner already has permanent access.",
        )
            .into_response());
    }
    if request.allow {
        sqlx::query(
            "INSERT INTO accounts(id,email) VALUES(?,?) ON CONFLICT(email) DO UPDATE SET allowed=1",
        )
        .bind(id())
        .bind(email)
        .execute(&a.pool)
        .await?;
    } else {
        revoke(&a, &email).await?;
    }
    list(State(a)).await
}

async fn revoke(a: &App, email: &str) -> anyhow::Result<()> {
    let mut tx = begin_sqlite_write(&a.pool).await?;
    let account: String = sqlx::query_scalar(
        "UPDATE accounts SET allowed=0 WHERE email=? AND allowed=1 AND id<>'owner' RETURNING id",
    )
    .bind(email)
    .fetch_one(&mut *tx)
    .await?;
    // End every session and invalidate the worker's run id in one commit.
    // This also makes pending jobs harmless if the address is re-invited.
    sqlx::query("DELETE FROM sessions WHERE owner=?")
        .bind(&account)
        .execute(&mut *tx)
        .await?;
    let chats: Vec<String> =
        sqlx::query_scalar("SELECT id FROM chats WHERE owner=? AND body->>'run'<>''")
            .bind(&account)
            .fetch_all(&mut *tx)
            .await?;
    for key in chats {
        let mut c: Chat = store::read(&mut tx, &account, &key).await?;
        c.finish("Access removed. Retry to continue.".into());
        c.save(&mut tx, &a.queue, &account, "").await?;
    }
    tx.commit().await?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invitation_and_message_limits() {
        let invite = |email: &str| {
            Access {
                email: email.into(),
                allow: true,
            }
            .validate()
        };
        assert!(invite("not an address").is_err());
        assert!(invite("person+alias@example.com").is_ok());
        let mut action = store::Action {
            op: "send".into(),
            text: "x".repeat(100_000),
            files: vec!["id".to_string(); 5],
            ..Default::default()
        };
        assert!(action.validate().is_ok());
        action.files.push("extra".into());
        assert!(action.validate().is_err());
        action.files.clear();
        action.text.push('x');
        assert!(action.validate().is_err());
    }
}
