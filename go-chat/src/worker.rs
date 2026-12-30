use crate::{
    files::Files,
    profiles::Profiles,
    store::{self, Turn},
};
use anyhow::Result;
use riverqueue::{
    Client, Job, QueueConfig, WorkContext, WorkOutcome, Workers, database::begin_sqlite_write,
};
use sqlx::SqlitePool;
use tokio::{
    sync::watch,
    time::{Duration, interval},
};

pub fn queue(pool: SqlitePool, profiles: Profiles, files: Files) -> Result<Client> {
    let mut workers = Workers::new();
    let db = pool.clone();
    workers.add_fn(move |ctx: WorkContext, job: Job<Turn>| {
        let pool = db.clone();
        let profiles = profiles.clone();
        let files = files.clone();
        async move {
            run(&ctx, &job.args, &pool, profiles, files).await?;
            Ok::<_, anyhow::Error>(WorkOutcome::Complete)
        }
    })?;
    Ok(Client::builder(pool)
        .workers(workers)
        .job_timeout(Duration::from_secs(900))
        .queue("default", QueueConfig::new(4))
        .build()?)
}

async fn run(
    ctx: &WorkContext,
    a: &Turn,
    pool: &SqlitePool,
    profiles: Profiles,
    files: Files,
) -> Result<()> {
    let client = ctx.client().unwrap();
    let mut tx = begin_sqlite_write(pool).await?;
    let mut c = match store::read(&mut tx, &a.owner, &a.id).await {
        Ok(c) => c,
        Err(e)
            if matches!(
                e.downcast_ref::<sqlx::Error>(),
                Some(sqlx::Error::RowNotFound)
            ) =>
        {
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    if a.run != c.run {
        return Ok(());
    }
    // Never bill a second time for a job that may already have reached Codex.
    if c.claimed {
        c.finish("Interrupted. Retry to continue.".into());
        c.save(&mut tx, client, &a.owner, &a.run).await?;
        tx.commit().await?;
        return Ok(());
    }
    // A queued job carries the account ID only. Resolve its active profile
    // again when claiming it, inside the same write transaction.
    let key: Option<String> = sqlx::query_scalar(
        "SELECT profile FROM accounts WHERE id=? AND allowed=1 AND profile IS NOT NULL",
    )
    .bind(&a.owner)
    .fetch_optional(&mut *tx)
    .await?;
    let p = match profiles.get(&a.owner, key.as_deref()) {
        Ok(p) => p,
        Err(_) => {
            c.finish("Connect your Codex account and retry.".into());
            c.save(&mut tx, client, &a.owner, &a.run).await?;
            tx.commit().await?;
            return Ok(());
        }
    };
    c.claimed = true;
    c.save(&mut tx, client, &a.owner, &a.run).await?;
    tx.commit().await?;
    let (send, recv) = watch::channel(String::new());
    let turn = p.turn(&files, &a.owner, &c, send);
    tokio::pin!(turn);
    let mut tick = interval(Duration::from_millis(180));
    let mut saved = String::new();
    loop {
        let result = tokio::select! {
         r=&mut turn=>Some(r),
         _=ctx.cancellation_token().cancelled()=>Some(Err(anyhow::anyhow!("Turn interrupted"))),
         _=tick.tick()=>None
        };
        let text = recv.borrow().clone();
        if result.is_none() && saved == text {
            let active: Option<String> =
                sqlx::query_scalar("SELECT body->>'run' FROM chats WHERE owner=? AND id=?")
                    .bind(&a.owner)
                    .bind(&a.id)
                    .fetch_optional(pool)
                    .await?;
            if active.as_deref() != Some(&a.run) {
                return Ok(());
            }
            continue;
        }
        let mut tx = begin_sqlite_write(pool).await?;
        let mut live = store::read(&mut tx, &a.owner, &a.id).await?;
        if live.run != a.run {
            return Ok(());
        }
        if live.kind == "reply" {
            live.messages.last_mut().unwrap().text = text.clone();
        }
        saved = text;
        let done = result.is_some();
        match result {
            Some(Ok(id)) => {
                live.thread = id;
                live.compacted |= live.kind == "compact";
                live.finish(String::new());
            }
            Some(Err(e)) => live.finish(e.to_string().chars().take(500).collect()),
            None => (),
        }
        live.save(&mut tx, client, &a.owner, &a.run).await?;
        tx.commit().await?;
        if done {
            return Ok(());
        }
    }
}
