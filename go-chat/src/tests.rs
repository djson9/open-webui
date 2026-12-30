use super::*;
mod oidc;
use serde_json::json;

fn provider(dir: &std::path::Path) -> codex::Provider {
    codex::Provider {
        home: dir.to_owned(),
        cwd: dir.to_owned(),
        program: std::fs::canonicalize("web/mock-codex.py").unwrap(),
        mcp: None,
        scratch: None,
    }
}
fn google(origin: &str) -> auth::Google {
    auth::Google::fixture(origin)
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
    let api = oidc::router(app)?;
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
async fn settled(a: &App, who: &str, id: &str) -> Result<store::Chat> {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let c = store::read(&mut *a.pool.acquire().await?, who, id).await?;
            if c.run.is_empty() {
                return Ok(c);
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await?
}

async fn done(a: &App, key: &str) -> Result<store::Chat> {
    settled(a, auth::OWNER, key).await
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
    let file = store::File {
        id: "file123".into(),
        name: "a.txt".into(),
        mime: "text/plain".into(),
    };
    a.files
        .upload("owner", &file, axum::body::Bytes::from_static(b"A"))
        .await?;
    sqlx::query("UPDATE files SET created=0")
        .execute(&a.pool)
        .await?;
    let mut send = action("send", "", "file");
    send.files.push("file123".into());
    let c = store::change(&a.pool, &a.queue, "owner", "new", send).await?;
    assert!(a.files.get("other", "file123").await.is_err());
    assert!(store::history(&a.pool, "other").await?.is_empty());
    assert!(
        store::change(&a.pool, &a.queue, "other", &c.id, action("delete", "", ""))
            .await
            .is_err()
    );
    let f = change(&a, &c.id, "fork", &c.messages[0].id, "").await?;
    change(&a, &c.id, "stop", &c.run, "").await?;
    change(&a, &c.id, "delete", "", "").await?;
    a.files.cleanup().await?;
    assert_eq!(a.files.get("owner", "file123").await?.2, b"A");
    change(&a, &f.id, "delete", "", "").await?;
    a.files.cleanup().await?;
    assert!(a.files.get("owner", "file123").await.is_err());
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
    assert_eq!(cb.headers()["referrer-policy"], "no-referrer");
    assert_eq!(cb.headers()["cache-control"], "no-store");
    assert!(!cb.headers().contains_key("set-cookie"));
    let html = cb.text().await?;
    assert!(html.contains("/app.js") && !html.contains("state=wrong"));
    let malformed = http
        .get(format!("{origin}/auth/callback?code=sensitive-example"))
        .send()
        .await?;
    assert_eq!(malformed.status(), 400);
    assert_eq!(malformed.text().await?, html);
    sqlx::query("INSERT INTO login_attempts VALUES (?,?,?,?,unixepoch()-1)")
        .bind(auth::digest("old-state"))
        .bind(auth::digest("old-browser"))
        .bind("nonce")
        .bind("verifier")
        .execute(&pool)
        .await?;
    let expired = http
        .get(format!(
            "{origin}/auth/callback?state=old-state&code=unused"
        ))
        .header("Cookie", "oauth=old-browser")
        .send()
        .await?;
    assert_eq!(expired.status(), 403);
    assert_eq!(expired.text().await?, html);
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

#[tokio::test]
async fn verified_google_subject_cannot_be_reassigned() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("identity.sqlite");
    let a = App::new(db.to_str().unwrap(), provider(temp.path()), google("")).await?;
    let mut user = google::Identity {
        sub: "subject_1".into(),
        email: "Alex@EXAMPLE.ORG".into(),
        email_verified: true,
        hd: Some("example.org".into()),
    };
    for missing in [
        google::Identity {
            hd: None,
            ..user.clone()
        },
        google::Identity {
            sub: String::new(),
            ..user.clone()
        },
        google::Identity {
            email: String::new(),
            ..user.clone()
        },
        google::Identity {
            email_verified: false,
            ..user.clone()
        },
    ] {
        assert!(auth::sign_in(&a.pool, &missing, None).await?.is_none());
    }
    let first = auth::sign_in(&a.pool, &user, None).await?.unwrap();
    let original = auth::digest(&first);
    let second = auth::sign_in(&a.pool, &user, Some(original.clone()))
        .await?
        .unwrap();
    assert_ne!(first, second);
    let sessions: Vec<String> = sqlx::query_scalar("SELECT digest FROM sessions")
        .fetch_all(&a.pool)
        .await?;
    assert_eq!(sessions, [auth::digest(&second)]);
    user.sub = "replacement".into();
    assert!(auth::sign_in(&a.pool, &user, None).await?.is_none());
    user = google::Identity {
        email: "test@gmail.com".into(),
        email_verified: true,
        sub: "subject_1".into(),
        hd: None,
    };
    assert!(auth::sign_in(&a.pool, &user, None).await?.is_none());
    sqlx::query("INSERT INTO accounts(id,email) VALUES('guest','test@gmail.com')")
        .execute(&a.pool)
        .await?;
    assert!(auth::sign_in(&a.pool, &user, None).await?.is_none());
    user.sub = "subject_2".into();
    let first = auth::sign_in(&a.pool, &user, None).await?;
    assert!(first.is_some());
    sqlx::query("UPDATE accounts SET allowed=0 WHERE id='guest'")
        .execute(&a.pool)
        .await?;
    assert!(auth::sign_in(&a.pool, &user, None).await?.is_none());
    sqlx::query("UPDATE accounts SET allowed=1 WHERE id='guest'")
        .execute(&a.pool)
        .await?;
    user.sub = "replacement".into();
    assert!(auth::sign_in(&a.pool, &user, None).await?.is_none());
    assert!(auth::setup(&a.pool, "another@gmail.com").await.is_err());
    Ok(())
}

#[tokio::test]
async fn denied_account_switch_only_revokes_the_current_browser() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let a = App::new(
        dir.path().join("db").to_str().unwrap(),
        provider(dir.path()),
        google(""),
    )
    .await?;
    let admin = google::Identity {
        email: "alex@example.org".into(),
        email_verified: true,
        sub: "admin-subject".into(),
        hd: Some("example.org".into()),
    };
    let other = auth::sign_in(&a.pool, &admin, None).await?.unwrap();
    for denied in [
        google::Identity {
            email: "guest@example.org".into(),
            sub: "uninvited".into(),
            ..admin.clone()
        },
        google::Identity {
            sub: "new-owner-of-address".into(),
            ..admin.clone()
        },
        google::Identity {
            email_verified: false,
            ..admin.clone()
        },
    ] {
        let previous = auth::sign_in(&a.pool, &admin, None).await?.unwrap();
        let result = auth::sign_in(&a.pool, &denied, Some(auth::digest(&previous))).await?;
        assert!(result.is_none());
        let sessions: Vec<String> = sqlx::query_scalar("SELECT digest FROM sessions")
            .fetch_all(&a.pool)
            .await?;
        assert_eq!(sessions, [auth::digest(&other)]);
        let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts")
            .fetch_one(&a.pool)
            .await?;
        assert_eq!(accounts, 1);
    }
    Ok(())
}

#[tokio::test]
async fn concurrent_first_login_pins_only_one_subject() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("identity.sqlite");
    let a = App::new(db.to_str().unwrap(), provider(temp.path()), google("")).await?;
    let first = google::Identity {
        email: "alex@example.org".into(),
        email_verified: true,
        sub: "first".into(),
        hd: Some("example.org".into()),
    };
    let second = google::Identity {
        sub: "second".into(),
        ..first.clone()
    };
    let (p, q) = tokio::join!(
        auth::sign_in(&a.pool, &first, None),
        auth::sign_in(&a.pool, &second, None)
    );
    assert_ne!(p?.is_some(), q?.is_some());
    Ok(())
}

#[tokio::test]
async fn invited_turns_have_private_workdirs_but_no_personal_login_or_mcp() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut host = provider(temp.path());
    host.mcp = Some(temp.path().join("private-config"));
    let owner = host.for_account(auth::OWNER)?;
    assert!(owner.mcp.is_some() && owner.scratch.is_none());
    let a = host.for_account("blair")?;
    let b = host.for_account("chris")?;
    assert_eq!(a.home, owner.home);
    assert_ne!(a.cwd, b.cwd);
    assert!(a.mcp.is_none() && b.mcp.is_none());
    assert!(a.for_account(auth::OWNER).is_err());
    assert!(host.for_account("").is_err());
    assert!(!a.models().await?.is_empty());
    assert!(!b.models().await?.is_empty());
    let work = b.scratch.as_ref().unwrap().path().to_owned();
    assert!(!work.join(".codex/auth.json").exists());
    drop(b);
    assert!(!work.exists());
    assert!(a.cwd.exists());
    Ok(())
}

#[tokio::test]
async fn every_api_route_requires_an_active_session() -> Result<()> {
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
    let task = tokio::spawn(async move { axum::serve(listener, api::router(a)).await.unwrap() });
    for path in [
        "me",
        "chats",
        "models",
        "members",
        "files/file",
        "chat/key",
        "chat/key/events",
    ] {
        let r = http.get(format!("{origin}/api/{path}")).send().await?;
        assert_eq!(r.status(), 401, "GET {path}");
        assert_eq!(r.headers()["cache-control"], "no-store");
    }
    for path in ["members", "logout", "chat/new", "files"] {
        let r = http
            .post(format!("{origin}/api/{path}"))
            .header("Origin", &origin)
            .send()
            .await?;
        assert_eq!(r.status(), 401, "POST {path}");
    }
    task.abort();
    Ok(())
}

#[tokio::test]
async fn old_owner_files_move_to_the_bound_owner_before_copying() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("single.sqlite");
    let db = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true),
    )
    .await?;
    sqlx::raw_sql("CREATE TABLE files(owner TEXT,id TEXT,name TEXT,mime TEXT,data BLOB,created INTEGER, PRIMARY KEY(owner,id));
        INSERT INTO files VALUES('alex@example.org','file','notes.txt','text/plain',x'4142',unixepoch());").execute(&db).await?;
    db.close().await;
    let app = App::new(path.to_str().unwrap(), provider(dir.path()), google("")).await?;
    assert_eq!(app.files.get("owner", "file").await?.2, b"AB");
    assert!(app.files.get("alex@example.org", "file").await.is_err());
    Ok(())
}

#[tokio::test]
async fn unverified_and_revoked_invitations_cannot_spend_the_server_allowance() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("chat.db");
    let open = || App::new(db.to_str().unwrap(), provider(temp.path()), google(""));
    let a = open().await?;
    sqlx::query("INSERT INTO accounts(id,email) VALUES('invited','blair@example.org')")
        .execute(&a.pool)
        .await?;
    let send = || action("send", "", "private question");
    assert!(
        store::change(&a.pool, &a.queue, "invited", "new", send())
            .await
            .is_err()
    );
    sqlx::query("UPDATE accounts SET google_sub='synthetic-sub' WHERE id='invited'")
        .execute(&a.pool)
        .await?;
    let c = store::change(&a.pool, &a.queue, "invited", "new", send()).await?;
    store::change(&a.pool, &a.queue, "invited", &c.id, send()).await?;
    sqlx::query("UPDATE accounts SET allowed=0 WHERE id='invited'")
        .execute(&a.pool)
        .await?;
    a.pool.close().await;
    let a = open().await?;
    let mut work = a.queue.start()?;
    let result = settled(&a, "invited", &c.id).await?;
    assert_eq!(result.error, "Access removed.");
    assert_eq!(result.pending.len(), 1);
    assert!(result.thread.is_empty());
    assert!(result.messages.last().unwrap().text.is_empty());
    assert!(
        store::change(&a.pool, &a.queue, "invited", "new", send())
            .await
            .is_err()
    );
    work.stop().await?;
    Ok(())
}

#[tokio::test]
async fn isolated_turns_fail_closed_without_exposing_the_operator_or_retrying() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let a = App::new(
        temp.path().join("db").to_str().unwrap(),
        provider(temp.path()),
        google(""),
    )
    .await?;
    sqlx::query(
        "INSERT INTO accounts(id,email,google_sub) VALUES('invited','blair@example.org','s')",
    )
    .execute(&a.pool)
    .await?;
    let mut work = a.queue.start()?;
    for fault in [
        "fixture-signed-out",
        "fixture-unsupported",
        "fixture-network",
        "fixture-rejected",
        "bad-model",
    ] {
        let path = temp.path().join(fault);
        std::fs::write(&path, [])?;
        let mut msg = action("send", "", "Synthetic prompt");
        if fault == "bad-model" {
            msg.model = "unexpected-provider".into();
        }
        let c = store::change(&a.pool, &a.queue, "invited", "new", msg).await?;
        let result = settled(&a, "invited", &c.id).await?;
        assert!(result.error.contains("contact the Chat admin"), "{fault}");
        assert!(!result.error.contains("example.org"));
        assert!(result.messages[1].failed && result.messages[1].text.is_empty());
        assert!(result.thread.is_empty());
        std::fs::remove_file(path)?;
    }
    work.stop().await?;
    Ok(())
}

#[tokio::test]
async fn invited_history_is_scoped_across_concurrent_chats_forks_compaction_and_edits() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let a = App::new(
        temp.path().join("db").to_str().unwrap(),
        provider(temp.path()),
        google(""),
    )
    .await?;
    let mut jobs = vec![];
    for who in ["blair", "chris"] {
        sqlx::query("INSERT INTO accounts(id,email,google_sub) VALUES(?,?,?)")
            .bind(who)
            .bind(format!("{who}@example.org"))
            .bind(who)
            .execute(&a.pool)
            .await?;
        let c = store::change(&a.pool, &a.queue, who, "new", action("send", "", who)).await?;
        store::change(
            &a.pool,
            &a.queue,
            who,
            &c.id,
            action("send", "", "Inspect isolated context"),
        )
        .await?;
        jobs.push(c.id);
    }
    let mut work = a.queue.start()?;
    let (first, second) = tokio::try_join!(
        settled(&a, "blair", &jobs[0]),
        settled(&a, "chris", &jobs[1])
    )?;
    assert_eq!(first.messages.len(), 4, "{}", first.error);
    assert_eq!(second.messages.len(), 4, "{}", second.error);
    assert!(first.messages[3].text.contains("blair") && !first.messages[3].text.contains("chris"));
    assert!(
        second.messages[3].text.contains("chris") && !second.messages[3].text.contains("blair")
    );
    assert!(first.thread.is_empty() && second.thread.is_empty());
    store::change(
        &a.pool,
        &a.queue,
        "blair",
        &first.id,
        action("compact", "", ""),
    )
    .await?;
    let compact = settled(&a, "blair", &first.id).await?;
    assert!(compact.compacted && compact.recap.as_ref().unwrap().through == 4);
    assert!(compact.for_browser().recap.is_none());
    let fork = store::change(
        &a.pool,
        &a.queue,
        "blair",
        &first.id,
        action("fork", &first.messages[1].id, ""),
    )
    .await?;
    assert!(fork.recap.is_none() && !fork.compacted && fork.thread.is_empty());
    let edited = store::change(
        &a.pool,
        &a.queue,
        "blair",
        &first.id,
        action("edit", &first.messages[1].id, "Updated answer"),
    )
    .await?;
    assert!(edited.recap.is_none() && !edited.compacted);
    store::change(
        &a.pool,
        &a.queue,
        "blair",
        &first.id,
        action("send", "", "Inspect isolated context"),
    )
    .await?;
    let c = settled(&a, "blair", &first.id).await?;
    assert!(c.messages.last().unwrap().text.contains("Updated answer"));
    work.stop().await?;
    Ok(())
}
