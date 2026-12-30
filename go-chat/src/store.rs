use crate::id;
use anyhow::{Context, Result, ensure};
use garde::Validate;
use riverqueue::{Client, JobArgs, database::begin_sqlite_write};
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection, SqlitePool};

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct File {
    pub id: String,
    pub name: String,
    pub mime: String,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Message {
    pub id: String,
    pub role: String,
    pub text: String,
    pub files: Vec<File>,
    pub model: String,
    pub failed: bool,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Recap {
    pub through: usize,
    pub text: String,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub pinned: bool,
    pub archived: bool,
    pub messages: Vec<Message>,
    pub pending: Vec<Message>,
    pub run: String,
    pub kind: String,
    pub error: String,
    pub thread: String,
    pub claimed: bool,
    pub revision: i64,
    pub compacted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recap: Option<Recap>,
}
#[derive(Deserialize, Default, Validate)]
#[serde(default, deny_unknown_fields)]
pub struct Action {
    #[garde(length(bytes, min = 1, max = 32))]
    pub op: String,
    #[garde(length(bytes, max = 96))]
    pub id: String,
    #[garde(length(bytes, max = 100_000))]
    pub text: String,
    #[garde(length(bytes, max = 159))]
    pub model: String,
    #[garde(length(max = 5), inner(length(bytes, min = 1, max = 96)))]
    pub files: Vec<String>,
}
#[derive(Clone, Debug, Deserialize, JobArgs, Serialize)]
#[river(kind = "chat_turn")]
pub struct Turn {
    pub owner: String,
    pub id: String,
    pub run: String,
}

pub async fn init(pool: &SqlitePool) -> Result<()> {
    sqlx::raw_sql(include_str!("schema.sql"))
        .execute(pool)
        .await?;
    sqlx::raw_sql(include_str!("files.sql"))
        .execute(pool)
        .await?;
    riverqueue::migrate::SqliteMigrator::new(pool.clone())
        .migrate_up()
        .await?;
    cleanup(pool).await
}
pub async fn cleanup(pool: &SqlitePool) -> Result<()> {
    sqlx::query("DELETE FROM login_attempts WHERE expires <= unixepoch()")
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE expires <= unixepoch()")
        .execute(pool)
        .await?;
    Ok(())
}
pub async fn read(conn: &mut SqliteConnection, owner: &str, id: &str) -> Result<Chat> {
    let body: String = sqlx::query_scalar("SELECT body FROM chats WHERE owner=? AND id=?")
        .bind(owner)
        .bind(id)
        .fetch_one(conn)
        .await?;
    Ok(serde_json::from_str(&body)?)
}
pub async fn history(pool: &SqlitePool, owner: &str) -> Result<Vec<serde_json::Value>> {
    let rows=sqlx::query("SELECT id,body->>'title' title,body->>'pinned' pinned,body->>'archived' archived,body->>'run' active,updated FROM chats WHERE owner=? ORDER BY updated DESC").bind(owner).fetch_all(pool).await?;
    Ok(rows.into_iter().map(|r|serde_json::json!({"id":r.get::<String,_>("id"),"title":r.get::<String,_>("title"),"pinned":r.get::<bool,_>("pinned"),"archived":r.get::<bool,_>("archived"),"run":r.get::<String,_>("active"),"updated":r.get::<f64,_>("updated")})).collect())
}
fn title(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(64)
        .collect()
}
// The owner is provisioned at setup. Invitees become eligible only after
// Google has verified the email and bound a stable subject to the invitation.
pub async fn authorized(conn: &mut SqliteConnection, owner: &str) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM accounts
        WHERE id=? AND allowed=1 AND (id='owner' OR google_sub IS NOT NULL))",
    )
    .bind(owner)
    .fetch_one(conn)
    .await?)
}
impl Chat {
    pub fn for_browser(mut self) -> Self {
        self.thread.clear();
        self.recap = None;
        self
    }
    fn start(&mut self, m: Message) {
        let model = m.model.clone();
        self.messages.push(m);
        self.messages.push(Message {
            id: id(),
            role: "assistant".into(),
            model,
            ..Default::default()
        });
        self.run = id();
        self.kind = "reply".into();
        self.error.clear();
        self.claimed = false;
    }
    fn next(&mut self) {
        let next = self.pending.remove(0);
        self.start(next);
    }
    fn invalidate_from(&mut self, changed: usize) {
        self.thread.clear();
        // A recap covers only an unchanged prefix. Later failed turns and
        // edits leave it usable. Earlier edits require replay from the start.
        if self.recap.as_ref().is_some_and(|r| r.through > changed) {
            self.recap = None;
        }
        self.compacted = self.recap.is_some();
    }
    pub fn finish(&mut self, problem: String) {
        if !problem.is_empty() && self.kind == "reply" {
            self.messages.last_mut().unwrap().failed = true;
            self.invalidate_from(self.messages.len() - 1);
        }
        self.error = problem;
        self.kind.clear();
        self.run.clear();
        self.claimed = false;
        if self.error.is_empty() && !self.pending.is_empty() {
            self.next()
        }
    }
    fn apply(&mut self, a: Action, files: Vec<File>) -> Result<()> {
        let text = a.text.trim();
        let i = self.messages.iter().position(|m| m.id == a.id);
        let idle = self.run.is_empty();
        match a.op.as_str() {
            "send" => {
                ensure!(!text.is_empty() || !files.is_empty(), "Empty message");
                ensure!(self.pending.len() < 10, "Queue full");
                if self.id.is_empty() {
                    self.id = id();
                    self.title = title(if text.is_empty() {
                        &files[0].name
                    } else {
                        text
                    });
                }
                let m = Message {
                    id: id(),
                    text: text.into(),
                    role: "user".into(),
                    model: a.model,
                    files,
                    failed: false,
                };
                if idle && self.pending.is_empty() {
                    self.start(m)
                } else {
                    self.pending.push(m)
                }
            }
            "stop" => {
                ensure!(!idle && self.run == a.id, "Turn already ended");
                self.finish("Stopped".into())
            }
            "pin" => self.pinned = !self.pinned,
            "archive" => self.archived = !self.archived,
            "rename" => {
                ensure!(!text.is_empty(), "Title required");
                self.title = title(text)
            }
            "compact" => {
                ensure!(
                    idle && !self.messages.is_empty(),
                    "Wait for the current turn"
                );
                self.run = id();
                self.kind = "compact".into();
                self.error.clear();
            }
            "resume" => {
                ensure!(idle && !self.pending.is_empty(), "Nothing to resume");
                self.next()
            }
            "unqueue" => {
                let index = self
                    .pending
                    .iter()
                    .position(|m| m.id == a.id)
                    .context("Message already sent")?;
                self.pending.remove(index);
            }
            "fork" => {
                let i = i.context("Message missing")?;
                ensure!(
                    idle || i + 1 < self.messages.len(),
                    "Wait for the reply to finish"
                );
                *self = Chat {
                    id: id(),
                    title: title(&format!("Fork · {}", self.title)),
                    messages: self.messages[..=i].to_vec(),
                    ..Default::default()
                };
            }
            "retry" | "edit" => {
                ensure!(idle, "Wait for the current turn");
                let mut i = i.context("Message missing")?;
                self.invalidate_from(if a.op == "retry" {
                    i.saturating_sub(1)
                } else {
                    i
                });
                self.error.clear();
                if a.op == "retry" {
                    ensure!(
                        i + 1 == self.messages.len()
                            && i > 0
                            && self.messages[i].role == "assistant",
                        "Retry the latest reply"
                    );
                    i -= 1;
                } else {
                    ensure!(!text.is_empty(), "Message required");
                    self.messages[i].text = text.into();
                    self.messages[i].failed = false;
                    if self.messages[i].role == "assistant" {
                        return Ok(());
                    }
                }
                let m = self.messages[i].clone();
                self.messages.truncate(i);
                self.start(m)
            }
            _ => anyhow::bail!("Unknown action"),
        }
        Ok(())
    }
    // Commit each new run with exactly one River job, including transitions out of a queue.
    pub async fn save(
        &mut self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        client: &Client,
        owner: &str,
        previous: &str,
    ) -> Result<()> {
        self.revision += 1;
        sqlx::query("INSERT INTO chats(owner,id,body,updated) VALUES(?,?,?,unixepoch('subsec')) ON CONFLICT(owner,id) DO UPDATE SET body=excluded.body,updated=excluded.updated")
   .bind(owner).bind(&self.id).bind(serde_json::to_string(self)?).execute(&mut **tx).await?;
        if !self.run.is_empty() && self.run != previous {
            client
                .insert(Turn {
                    owner: owner.into(),
                    id: self.id.clone(),
                    run: self.run.clone(),
                })
                .tx(tx)
                .await?;
        }
        Ok(())
    }
}
pub async fn change(
    pool: &SqlitePool,
    client: &Client,
    owner: &str,
    key: &str,
    a: Action,
) -> Result<Chat> {
    a.validate()
        .context("Invalid message. Check the length and attachment count.")?;
    let mut tx = begin_sqlite_write(pool).await?;
    // Recheck inside the write transaction in case access changed since
    // the request was authenticated.
    if !authorized(&mut tx, owner).await? {
        return Err(sqlx::Error::RowNotFound.into());
    }
    let mut c = if key == "new" {
        ensure!(a.op == "send", "No active conversation");
        Chat::default()
    } else {
        read(&mut tx, owner, key).await?
    };
    let before = c.run.clone();
    let mut files = vec![];
    for file in &a.files {
        let (name, mime) =
            sqlx::query_as("SELECT name,mime FROM files WHERE owner=? AND id=? AND state='ready'")
                .bind(owner)
                .bind(file)
                .fetch_one(&mut *tx)
                .await?;
        files.push(File {
            id: file.clone(),
            name,
            mime,
        })
    }
    if a.op == "delete" {
        ensure!(c.run.is_empty(), "Stop the active reply first");
        sqlx::query("DELETE FROM chats WHERE owner=? AND id=?")
            .bind(owner)
            .bind(key)
            .execute(&mut *tx)
            .await?;
        c = Chat::default()
    } else {
        c.apply(a, files)?;
        c.save(&mut tx, client, owner, &before).await?;
    }
    tx.commit().await?;
    Ok(c)
}
