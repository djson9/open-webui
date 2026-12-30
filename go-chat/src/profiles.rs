//! Only the operator can use the host CLI, its credentials or its MCP tools.
//! Each successful guest connection gets a fresh directory. A failed or
//! abandoned connection never becomes eligible to serve a River job.
use crate::{auth::OWNER, codex::Provider};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    fs::DirBuilder,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct Profiles {
    operator: Provider,
    root: PathBuf,
    connecting: Arc<Mutex<HashSet<String>>>,
}
impl Profiles {
    pub fn new(operator: Provider, root: PathBuf) -> Result<Self> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)?;
        Ok(Self {
            operator,
            root: root.canonicalize()?,
            connecting: Default::default(),
        })
    }
    fn path(&self, key: &str) -> Result<PathBuf> {
        ensure!(
            key.len() == 24 && key.bytes().all(|c| c.is_ascii_alphanumeric()),
            "Invalid Codex profile"
        );
        Ok(self.root.join(key))
    }
    pub fn get(&self, account: &str, key: Option<&str>) -> Result<Provider> {
        let key = key.context("Connect your Codex account first.")?;
        if account == OWNER {
            ensure!(key == OWNER, "Missing owner profile");
            return Ok(self.operator.clone());
        }
        let home = self.path(key)?;
        ensure!(home.canonicalize()? == home, "Invalid profile directory");
        Ok(Provider {
            home: home.join(".codex"),
            cwd: home.join("work"),
            program: self.operator.program.clone(),
            mcp: None,
            guest: true,
        })
    }
    pub fn start(&self, account: &str) -> Result<Pending> {
        ensure!(account != OWNER, "The owner uses the server login.");
        ensure!(
            self.connecting.lock().unwrap().insert(account.into()),
            "A connection is already in progress. Finish it in the other tab."
        );
        let mut pending = Pending {
            account: account.into(),
            profiles: self.clone(),
            dir: None,
        };
        let dir = tempfile::Builder::new()
            .prefix("")
            .rand_bytes(24)
            .tempdir_in(&self.root)?;
        for sub in [".codex", "work", "tmp"] {
            DirBuilder::new().mode(0o700).create(dir.path().join(sub))?;
        }
        pending.dir = Some(dir);
        Ok(pending)
    }
    // The profile is dedicated to one connection. Removing it signs out
    // locally and discards Codex-side sessions. The app stores chats in SQLite.
    pub async fn discard(&self, key: &str) -> Result<()> {
        let path = self.path(key)?;
        if let Err(e) = tokio::fs::remove_dir_all(path).await
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
        Ok(())
    }
}

pub struct Pending {
    account: String,
    profiles: Profiles,
    dir: Option<tempfile::TempDir>,
}
impl Pending {
    pub fn key(&self) -> &str {
        self.dir
            .as_ref()
            .unwrap()
            .path()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
    }
    pub fn provider(&self) -> Result<Provider> {
        self.profiles.get(&self.account, Some(self.key()))
    }
    pub fn keep(mut self) {
        let _ = self.dir.take().unwrap().keep();
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.profiles
            .connecting
            .lock()
            .unwrap()
            .remove(&self.account);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requests a real OpenAI device code in a temporary profile and immediately cancels"]
    async fn device_handshake() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profiles = Profiles::new(Provider::from_env()?, dir.path().join("users"))?;
        let pending = profiles.start("guest")?;
        let guest = pending.provider()?;
        let login = tokio::time::timeout(std::time::Duration::from_secs(40), guest.device_login())
            .await??;
        ensure!(!login.code.is_empty(), "Missing device prompt");
        drop(login);
        Ok(())
    }
    #[tokio::test]
    #[ignore = "checks a new guest profile against the installed Codex CLI"]
    async fn isolated_cli() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profiles = Profiles::new(Provider::from_env()?, dir.path().join("users"))?;
        let pending = profiles.start("guest")?;
        let guest = pending.provider()?;
        let result = guest.models().await;
        ensure!(
            matches!(result,Err(ref e) if e.to_string().contains("Reconnect your Codex account")),
            "Fresh CLI did not report a signed-out guest"
        );
        ensure!(
            !guest.home.join("auth.json").exists(),
            "Unexpected cached credentials"
        );
        Ok(())
    }
}
