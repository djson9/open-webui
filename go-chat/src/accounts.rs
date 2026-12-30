//! Invitation and Codex connection lifecycle. Account IDs and profile keys
//! originate here or in the Google callback, never in a browser request.
use crate::{
    App,
    api::Api,
    auth::Session,
    id,
    store::{self, Chat},
};
use anyhow::{Context, ensure};
use axum::{
    Extension, Json,
    body::Body,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use garde::Validate;
use riverqueue::database::begin_sqlite_write;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{convert::Infallible, time::Duration};
use tokio::time::{interval, timeout};

pub async fn me(Extension(s): Extension<Session>) -> Json<Value> {
    Json(json!({"id":s.id,"email":s.email,"admin":s.admin(),"linked":s.profile.is_some()}))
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
        unlink(&a, &email, true).await?;
    }
    list(State(a)).await
}
pub async fn disconnect(State(a): State<App>, Extension(s): Extension<Session>) -> Api<StatusCode> {
    unlink(&a, &s.email, false).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unlink(a: &App, email: &str, revoke: bool) -> anyhow::Result<()> {
    let mut tx = begin_sqlite_write(&a.pool).await?;
    let (account, profile): (String, Option<String>) = sqlx::query_as(
        "SELECT id,profile FROM accounts WHERE email=? AND allowed=1 AND id<>'owner'",
    )
    .bind(email)
    .fetch_one(&mut *tx)
    .await?;
    let chats: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM chats WHERE owner=? AND (body->>'run'<>'' OR body->>'thread'<>'')",
    )
    .bind(&account)
    .fetch_all(&mut *tx)
    .await?;
    for key in chats {
        let mut c: Chat = store::read(&mut tx, &account, &key).await?;
        if !c.run.is_empty() {
            ensure!(revoke, "Stop active replies before disconnecting Codex.");
            c.finish("Access removed. Connect Codex and retry.".into());
        }
        // A replacement profile must replay this user's saved history instead
        // of trying to open a thread owned by the disconnected profile.
        c.thread.clear();
        c.compacted = false;
        c.save(&mut tx, &a.queue, &account, "").await?;
    }
    sqlx::query("UPDATE accounts SET allowed=?,profile=NULL WHERE id=?")
        .bind(!revoke)
        .bind(&account)
        .execute(&mut *tx)
        .await?;
    if revoke {
        sqlx::query("DELETE FROM sessions WHERE owner=?")
            .bind(&account)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    if let Some(profile) = profile {
        a.profiles.discard(&profile).await?
    }
    Ok(())
}

pub async fn connect(State(a): State<App>, Extension(s): Extension<Session>) -> Api<Response> {
    if s.profile.is_some() {
        return Ok((StatusCode::CONFLICT, "Codex is already connected.").into_response());
    }
    let pending = a.profiles.start(&s.id)?;
    let p = pending.provider()?;
    let Ok(Ok(login)) = timeout(Duration::from_secs(30), p.device_login()).await else {
        return Ok((
            StatusCode::BAD_GATEWAY,
            "Could not start Codex sign-in. Try again.",
        )
            .into_response());
    };
    // Only a one-time user code reaches this browser. Dropping the response
    // cancels the CLI login and drops its temporary directory.
    let body = async_stream::stream! {
        yield Ok::<_,Infallible>(format!("{}\n",json!({"code":login.code})));
        let finish=timeout(Duration::from_secs(600),login.finish());
        tokio::pin!(finish);
        let mut tick=interval(Duration::from_secs(3));
        let success=loop {
            tokio::select! {
                result=&mut finish => break matches!(result,Ok(Ok(()))),
                _=tick.tick()=>{
                    if !s.active(&a.pool).await {break false;}
                    yield Ok("\n".to_string());
                }
            }
        };
        let linked=success && matches!(sqlx::query("UPDATE accounts SET profile=? WHERE id=? AND profile IS NULL AND allowed=1 AND EXISTS (SELECT 1 FROM sessions WHERE owner=accounts.id AND digest=? AND expires>unixepoch())")
            .bind(pending.key()).bind(&s.id).bind(&s.hash).execute(&a.pool).await, Ok(result) if result.rows_affected()==1);
        if linked {pending.keep()}
        yield Ok(format!("{}\n",json!({"linked":linked})));
    };
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-ndjson"),
            (header::HeaderName::from_static("x-accel-buffering"), "no"),
        ],
        Body::from_stream(body),
    )
        .into_response())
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
