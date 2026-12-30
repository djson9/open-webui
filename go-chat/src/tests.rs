use super::*;
use axum::{Json, extract::Query, response::Redirect, routing::get};
use serde_json::json;
use std::collections::HashMap;

fn provider(dir: &std::path::Path) -> codex::Provider {
    codex::Provider {
        home: dir.to_owned(),
        cwd: dir.to_owned(),
        program: std::fs::canonicalize("web/mock-codex.py").unwrap(),
        mcp: None,
    }
}
fn google(origin: &str) -> auth::Google {
    auth::Google {
        owner: "alex@example.org".into(),
        origin: origin.into(),
        client_id: "test".into(),
        secret: "test".into(),
        authorize: format!("{origin}/oauth"),
        token: format!("{origin}/token"),
        info: format!("{origin}/info"),
    }
}
async fn mock_login(Query(q): Query<HashMap<String, String>>) -> Redirect {
    assert_eq!(q["code_challenge_method"], "S256");
    Redirect::to(&format!("/auth/callback?code=test&state={}", q["state"]))
}
#[tokio::test]
#[ignore = "local browser automation server"]
async fn browser_server() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("test.db");
    let p = if env::var_os("LIVE_CODEX").is_some() {
        codex::Provider::from_env()?
    } else {
        provider(temp.path())
    };
    let app = App::new(db.to_str().unwrap(), p, google("http://127.0.0.1:18769")).await?;
    let _run = app.queue.start()?;
    let api = api::router(app)
        .route("/oauth", get(mock_login))
        .route(
            "/token",
            axum::routing::post(async || Json(json!({"access_token":"test"}))),
        )
        .route(
            "/info",
            get(async || Json(json!({"email":"alex@example.org","email_verified":true}))),
        );
    axum::serve(tokio::net::TcpListener::bind("127.0.0.1:18769").await?, api).await?;
    Ok(())
}

fn action(op: &str, id: &str, text: &str) -> store::Action {
    store::Action {
        op: op.into(),
        id: id.into(),
        text: text.into(),
        ..Default::default()
    }
}
async fn change(a: &App, chat: &str, op: &str, id: &str, text: &str) -> Result<store::Chat> {
    store::change(&a.pool, &a.queue, "owner", chat, action(op, id, text)).await
}
async fn read(a: &App, key: &str) -> Result<store::Chat> {
    let mut conn = a.pool.acquire().await?;
    store::read(&mut conn, "owner", key).await
}
async fn done(a: &App, key: &str) -> Result<store::Chat> {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let c = read(a, key).await?;
            if c.run.is_empty() {
                return Ok(c);
            }
            tokio::time::sleep(Duration::from_millis(80)).await
        }
    })
    .await?
}

#[tokio::test]
async fn durable_queue_concurrent_chats_and_edits() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("chat.db");
    let path = db.to_str().unwrap();
    let a = App::new(path, provider(tmp.path()), google("")).await?;
    let c = change(&a, "new", "send", "", "one").await?;
    change(&a, &c.id, "send", "", "two").await?;
    let d = change(&a, "new", "send", "", "other").await?;
    a.pool.close().await;
    drop(a);
    // Reopen the database with pending jobs and rerun migrations before work begins.
    let a = App::new(path, provider(tmp.path()), google("")).await?;
    let mut work = a.queue.start()?;
    let (x, y) = tokio::join!(done(&a, &c.id), done(&a, &d.id));
    let x = x?;
    let y = y?;
    assert_eq!(x.messages.len(), 4, "{}", x.error);
    assert!(x.pending.is_empty());
    assert_eq!(x.messages[2].text, "two");
    assert!(y.error.is_empty());
    let m = &x.messages[1];
    let updated = change(&a, &x.id, "edit", &m.id, "corrected").await?;
    assert!(updated.thread.is_empty());
    assert_eq!(updated.messages.len(), 4);
    let fork = change(&a, &x.id, "fork", &m.id, "").await?;
    assert_eq!(fork.messages.len(), 2);
    change(&a, &x.id, "delete", "", "").await?;
    assert_eq!(read(&a, &fork.id).await?.messages[1].text, "corrected");
    work.stop().await?;
    Ok(())
}

#[tokio::test]
async fn stop_pauses_pending_and_stale_events_are_harmless() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let a = App::new(
        dir.path().join("db").to_str().unwrap(),
        provider(dir.path()),
        google(""),
    )
    .await?;
    let c = change(&a, "new", "send", "", "one").await?;
    let (x, y) = tokio::join!(
        change(&a, &c.id, "send", "", "two"),
        change(&a, &c.id, "send", "", "three")
    );
    x?;
    y?;
    let stopped = change(&a, &c.id, "stop", &c.run, "").await?;
    assert_eq!(stopped.pending.len(), 2);
    let next = change(&a, &c.id, "resume", "", "").await?;
    assert_ne!(next.run, c.run);
    assert!(change(&a, &c.id, "stop", &c.run, "").await.is_err());
    assert!(change(&a, &c.id, "compact", "", "").await.is_err());
    let mut work = a.queue.start()?;
    let end = done(&a, &c.id).await?;
    assert_eq!(end.messages.len(), 6);
    assert_eq!(end.messages[2].text, stopped.pending[0].text);
    assert!(end.messages[1].failed);
    work.stop().await?;
    Ok(())
}

#[tokio::test]
async fn file_ownership_and_retention() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let a = App::new(
        dir.path().join("db").to_str().unwrap(),
        provider(dir.path()),
        google(""),
    )
    .await?;
    sqlx::query("INSERT INTO files VALUES ('owner','file123','a.txt','text/plain',x'41',0)")
        .execute(&a.pool)
        .await?;
    let mut send = action("send", "", "file");
    send.files.push("file123".into());
    let c = store::change(&a.pool, &a.queue, "owner", "new", send).await?;
    assert!(store::file(&a.pool, "other", "file123").await.is_err());
    assert!(store::history(&a.pool, "other").await?.is_empty());
    assert!(
        store::change(&a.pool, &a.queue, "other", &c.id, action("delete", "", ""))
            .await
            .is_err()
    );
    let f = change(&a, &c.id, "fork", &c.messages[0].id, "").await?;
    change(&a, &c.id, "stop", &c.run, "").await?;
    change(&a, &c.id, "delete", "", "").await?;
    store::cleanup(&a.pool).await?;
    assert_eq!(store::file(&a.pool, "owner", "file123").await?.2, b"A");
    change(&a, &f.id, "delete", "", "").await?;
    store::cleanup(&a.pool).await?;
    assert!(store::file(&a.pool, "owner", "file123").await.is_err());
    Ok(())
}

#[tokio::test]
async fn invalid_state_expired_session_and_cross_origin_are_rejected() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let origin = format!("http://{}", listener.local_addr()?);
    let a = App::new(
        dir.path().join("db").to_str().unwrap(),
        provider(dir.path()),
        google(&origin),
    )
    .await?;
    let http = reqwest::Client::new();
    let pool = a.pool.clone();
    let task = tokio::spawn(async move { axum::serve(listener, api::router(a)).await.unwrap() });
    let cb = http
        .get(format!("{origin}/auth/callback?state=wrong&code=test"))
        .header("Cookie", "oauth=good.verifier")
        .send()
        .await?;
    assert_eq!(cb.status(), 403);
    sqlx::query("INSERT INTO sessions VALUES (?,?,unixepoch()-30)")
        .bind(auth::digest("expired"))
        .bind("alex@example.org")
        .execute(&pool)
        .await?;
    let me = http
        .get(format!("{origin}/api/me"))
        .header("Cookie", "session=expired")
        .send()
        .await?;
    assert_eq!(me.status(), 401);
    let outside = http
        .post(format!("{origin}/api/chat/new"))
        .header("Origin", "https://other.example")
        .json(&json!({"op":"send","text":"outside"}))
        .send()
        .await?;
    assert_eq!(outside.status(), 403);
    task.abort();
    Ok(())
}

#[tokio::test]
async fn failed_turn_preserves_queue() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut p = provider(dir.path());
    p.program = dir.path().join("absent");
    let a = App::new(dir.path().join("db").to_str().unwrap(), p, google("")).await?;
    let c = change(&a, "new", "send", "", "first").await?;
    change(&a, &c.id, "send", "", "second").await?;
    let mut work = a.queue.start()?;
    let c = done(&a, &c.id).await?;
    assert!(c.error.contains("start Codex"));
    assert!(c.messages[1].failed);
    assert_eq!(c.pending[0].text, "second");
    work.stop().await?;
    Ok(())
}
