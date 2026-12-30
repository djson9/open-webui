//! File bytes live behind the object_store interface. SQLite holds ownership,
//! integrity metadata and a durable record of unfinished uploads and removals.
use crate::{auth::digest, store::File};
use anyhow::{Context, Result, ensure};
use object_store::{ObjectStore, ObjectStoreExt, PutMode, local::LocalFileSystem, path::Path};
use riverqueue::database::begin_sqlite_write;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::{fs::DirBuilder, os::unix::fs::DirBuilderExt, path::PathBuf, sync::Arc};

#[derive(Clone)]
pub struct Files {
    db: SqlitePool,
    objects: Arc<dyn ObjectStore>,
}

// Untrusted filenames and email addresses never become filesystem paths.
fn key(owner: &str, id: &str) -> Path {
    Path::from(format!("v1/{}/{}", digest(owner), digest(id)))
}

impl Files {
    pub async fn open(db: SqlitePool, dir: PathBuf) -> Result<Self> {
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let objects = Arc::new(LocalFileSystem::new_with_prefix(dir)?);
        let files = Self { db, objects };
        files.migrate().await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS files_expiry ON files(created)")
            .execute(&files.db)
            .await?;
        Ok(files)
    }

    // A crash can leave either a legacy row or a fully verified new row.
    // Repeating an interrupted copy verifies any object already at that key.
    async fn migrate(&self) -> Result<()> {
        let mut tx = begin_sqlite_write(&self.db).await?;
        let legacy: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('files') WHERE name='data')",
        )
        .fetch_one(&mut *tx)
        .await?;
        if legacy {
            sqlx::query("ALTER TABLE files RENAME TO legacy_files")
                .execute(&mut *tx)
                .await?;
        }
        sqlx::raw_sql(include_str!("files.sql"))
            .execute(&mut *tx)
            .await?;
        let resume: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='legacy_files')",
        )
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        if !resume {
            return Ok(());
        }
        while let Some((owner, id, data)) = sqlx::query_as::<_, (String, String, Vec<u8>)>(
            "SELECT owner,id,data FROM legacy_files LIMIT 1",
        )
        .fetch_optional(&self.db)
        .await?
        {
            let path = key(&owner, &id);
            match self
                .objects
                .put_opts(&path, data.clone().into(), PutMode::Create.into())
                .await
            {
                Ok(_) | Err(object_store::Error::AlreadyExists { .. }) => (),
                Err(e) => return Err(e.into()),
            }
            let bytes = self.objects.get(&path).await?.bytes().await?;
            ensure!(
                bytes.as_ref() == data,
                "Existing attachment failed verification. The SQLite copy is preserved."
            );
            let mut tx = begin_sqlite_write(&self.db).await?;
            sqlx::query("INSERT INTO files(owner,id,name,mime,size,checksum,state,created)
                SELECT owner,id,name,mime,length(data),?,'ready',created FROM legacy_files WHERE owner=? AND id=?")
                .bind(Sha256::digest(&data).to_vec()).bind(&owner).bind(&id).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM legacy_files WHERE owner=? AND id=?")
                .bind(owner)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
        }
        sqlx::query("DROP TABLE legacy_files")
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn upload(&self, owner: &str, file: &File, data: axum::body::Bytes) -> Result<()> {
        sqlx::query(
            "INSERT INTO files(owner,id,name,mime,size,checksum,state)
            SELECT id,?,?,?,?,?,'staging' FROM accounts WHERE id=? AND allowed=1 RETURNING id",
        )
        .bind(&file.id)
        .bind(&file.name)
        .bind(&file.mime)
        .bind(data.len() as i64)
        .bind(Sha256::digest(&data).to_vec())
        .bind(owner)
        .fetch_one(&self.db)
        .await?;
        self.objects
            .put_opts(&key(owner, &file.id), data.into(), PutMode::Create.into())
            .await
            .context("Could not store the attachment.")?;
        sqlx::query("UPDATE files SET state='ready' WHERE owner=? AND id=? AND state='staging' RETURNING id")
            .bind(owner).bind(&file.id).fetch_one(&self.db).await?;
        Ok(())
    }
    pub async fn get(&self, owner: &str, id: &str) -> Result<(String, String, Vec<u8>)> {
        let (name, mime, size, checksum): (String, String, i64, Vec<u8>) = sqlx::query_as(
            "SELECT name,mime,size,checksum FROM files WHERE owner=? AND id=? AND state='ready'",
        )
        .bind(owner)
        .bind(id)
        .fetch_one(&self.db)
        .await?;
        let object = self
            .objects
            .get(&key(owner, id))
            .await
            .context("The attachment is unavailable.")?;
        ensure!(
            object.meta.size == size as u64,
            "The attachment size changed."
        );
        let bytes = object
            .bytes()
            .await
            .context("Could not read the attachment.")?;
        ensure!(
            Sha256::digest(&bytes).as_slice() == checksum,
            "The attachment failed verification."
        );
        Ok((name, mime, bytes.to_vec()))
    }

    pub async fn cleanup(&self) -> Result<()> {
        // Mark first. Another transaction cannot attach an object while its
        // deletion is in progress. Failed deletes are retried next time.
        sqlx::query("UPDATE files SET state='deleting' WHERE created < unixepoch()-86400
            AND NOT EXISTS (SELECT 1 FROM chats WHERE chats.owner=files.owner AND instr(body,files.id)>0)")
            .execute(&self.db).await?;
        let pending: Vec<(String, String)> =
            sqlx::query_as("SELECT owner,id FROM files WHERE state='deleting'")
                .fetch_all(&self.db)
                .await?;
        for (owner, id) in pending {
            match self.objects.delete(&key(&owner, &id)).await {
                Ok(()) | Err(object_store::Error::NotFound { .. }) => (),
                Err(e) => return Err(e.into()),
            }
            sqlx::query("DELETE FROM files WHERE owner=? AND id=? AND state='deleting'")
                .bind(owner)
                .bind(id)
                .execute(&self.db)
                .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Bytes;
    use object_store::memory::InMemory;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn legacy() -> Result<SqlitePool> {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::raw_sql("CREATE TABLE files(owner TEXT,id TEXT,name TEXT,mime TEXT,data BLOB,created INTEGER,PRIMARY KEY(owner,id));
          INSERT INTO files VALUES ('member','f','../../example.txt','text/plain',x'63686174',55);")
            .execute(&db).await?;
        Ok(db)
    }

    #[tokio::test]
    async fn migration_recovers_after_interruption_without_overwriting_bytes() -> Result<()> {
        let files = Files {
            db: legacy().await?,
            objects: Arc::new(InMemory::new()),
        };
        let path = key("member", "f");
        files
            .objects
            .put(&path, Bytes::from_static(b"oops").into())
            .await?;
        assert!(files.migrate().await.is_err());
        let original: Vec<u8> = sqlx::query_scalar("SELECT data FROM legacy_files")
            .fetch_one(&files.db)
            .await?;
        assert_eq!(original, b"chat");
        files.objects.put(&path, original.into()).await?;
        files.migrate().await?;
        files.migrate().await?;
        assert_eq!(files.get("member", "f").await?.2, b"chat");
        assert!(files.get("other", "f").await.is_err());
        let metadata: (i64, String, i64) = sqlx::query_as("SELECT size,state,created FROM files")
            .fetch_one(&files.db)
            .await?;
        assert_eq!(metadata, (4, "ready".into(), 55));
        let blobs: i64 =
            sqlx::query_scalar("SELECT count(*) FROM pragma_table_info('files') WHERE name='data'")
                .fetch_one(&files.db)
                .await?;
        assert_eq!(blobs, 0);
        files
            .objects
            .put(&path, Bytes::from_static(b"oops").into())
            .await?;
        assert!(files.get("member", "f").await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn local_store_survives_restart_and_recovers_pending_deletes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = legacy().await?;
        sqlx::query("CREATE TABLE chats(owner TEXT,body TEXT)")
            .execute(&db)
            .await?;
        let path = key("member", "f");
        let folder = dir.path().join("store");
        let files = Files::open(db.clone(), folder.clone()).await?;
        assert!(files.objects.head(&path).await.is_ok());
        drop(files);
        let reopened = Files::open(db.clone(), folder).await?;
        assert_eq!(reopened.get("member", "f").await?.2, b"chat");
        sqlx::query("UPDATE files SET state='deleting'")
            .execute(&db)
            .await?;
        assert!(reopened.get("member", "f").await.is_err());
        reopened.cleanup().await?;
        assert!(matches!(
            reopened.objects.head(&path).await,
            Err(object_store::Error::NotFound { .. })
        ));
        reopened.cleanup().await?;
        assert!(!dir.path().join("example.txt").exists());
        Ok(())
    }
}
