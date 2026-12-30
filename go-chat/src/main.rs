mod accounts;
mod api;
mod auth;
mod codex;
mod files;
mod google;
mod profiles;
mod store;
mod worker;

use anyhow::Result;
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use std::{env, sync::Arc, time::Duration};
use tokio::signal;

fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

#[derive(Clone)]
struct App {
    pool: SqlitePool,
    queue: riverqueue::Client,
    profiles: profiles::Profiles,
    files: files::Files,
    google: Arc<auth::Google>,
}
impl App {
    async fn new(path: &str, provider: codex::Provider, google: auth::Google) -> Result<Self> {
        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(8));
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(opts)
            .await?;
        store::init(&pool).await?;
        auth::setup(&pool, &google.owner).await?;
        let files = files::Files::open(pool.clone(), format!("{path}.files").into()).await?;
        files.cleanup().await?;
        let profiles = profiles::Profiles::new(provider, format!("{path}.users").into())?;
        let queue = worker::queue(pool.clone(), profiles.clone(), files.clone())?;
        Ok(Self {
            pool,
            profiles,
            files,
            queue,
            google: Arc::new(google),
        })
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let app = App::new(
        &env::var("CHAT_DB").unwrap_or_else(|_| "chat.sqlite".into()),
        codex::Provider::from_env()?,
        auth::Google::load()?,
    )
    .await?;
    let addr = env::var("CHAT_ADDR").unwrap_or_else(|_| "127.0.0.1:8769".into());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    anyhow::ensure!(
        listener.local_addr()?.ip().is_loopback(),
        "Bind to loopback behind the proxy"
    );
    let mut run = app.queue.start()?;
    let db = app.pool.clone();
    let files = app.files.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            if let Err(e) = files.cleanup().await {
                eprintln!("Attachment cleanup: {e}")
            }
            if let Err(e) = store::cleanup(&db).await {
                eprintln!("cleanup: {e}")
            }
        }
    });
    let mut term = signal::unix::signal(signal::unix::SignalKind::terminate())?;
    println!("Go Chat on {addr}");
    axum::serve(listener, api::router(app))
        .with_graceful_shutdown(async move {
            tokio::select! {_=term.recv()=>(),_=signal::ctrl_c()=>()}
        })
        .await?;
    run.stop().await?;
    Ok(())
}

#[cfg(test)]
mod tests;
