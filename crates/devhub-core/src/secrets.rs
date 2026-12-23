//! The only place secrets live (security rule 1): the OS keychain. Values never leave the core.

use std::collections::HashMap;
use std::sync::Mutex;

pub const KEYCHAIN_SERVICE: &str = "dev.devhub.app";

/// Secret names used across the app (stable: renaming one would lose existing logins).
pub mod names {
    pub const NOTION_TOKEN: &str = "notion.token";
    pub const TELEGRAM_TOKEN: &str = "telegram.botToken";
    pub const CLAUDE_API_KEY: &str = "claude.apiKey";
    pub const GOOGLE_REFRESH_TOKEN: &str = "google.refreshToken";
    pub const GOOGLE_CLIENT_SECRET: &str = "google.clientSecret";
}

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("invalid secret name")]
    BadName,
    #[error("refusing to store an empty secret")]
    Empty,
    #[error("keychain: {0}")]
    Keychain(String),
}

pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError>;
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError>;
    fn delete(&self, name: &str) -> Result<bool, SecretError>;
    fn has(&self, name: &str) -> Result<bool, SecretError> {
        Ok(self.get(name)?.is_some())
    }
}

/// `^[a-z][a-zA-Z0-9._-]{1,63}$`.
pub fn check_name(name: &str) -> Result<(), SecretError> {
    let mut chars = name.chars();
    let ok = name.len() >= 2
        && name.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(SecretError::BadName)
    }
}

/// macOS Keychain / Windows Credential Manager.
pub struct Keychain {
    service: String,
}

impl Keychain {
    pub fn new(service: &str) -> Self {
        Self { service: service.to_string() }
    }
    fn entry(&self, name: &str) -> Result<keyring::Entry, SecretError> {
        check_name(name)?;
        keyring::Entry::new(&self.service, name).map_err(|e| SecretError::Keychain(e.to_string()))
    }
}

impl SecretStore for Keychain {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        match self.entry(name)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(SecretError::Keychain(e.to_string())),
        }
    }
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        if value.is_empty() {
            return Err(SecretError::Empty);
        }
        self.entry(name)?
            .set_password(value)
            .map_err(|e| SecretError::Keychain(e.to_string()))
    }
    fn delete(&self, name: &str) -> Result<bool, SecretError> {
        match self.entry(name)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(e) => Err(SecretError::Keychain(e.to_string())),
        }
    }
}

/// Tests only.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl SecretStore for MemoryStore {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        check_name(name)?;
        Ok(self.0.lock().unwrap().get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        check_name(name)?;
        if value.is_empty() {
            return Err(SecretError::Empty);
        }
        self.0.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<bool, SecretError> {
        check_name(name)?;
        Ok(self.0.lock().unwrap().remove(name).is_some())
    }
}

/// DEV/TEST ONLY: secrets in a JSON file for E2E, so test runs never touch the real keychain or
/// trigger macOS keychain access prompts. Only `devhub-testserver` can select it; the desktop
/// app never does.
pub struct TestFileStore {
    path: std::path::PathBuf,
    lock: std::sync::Mutex<()>,
}

impl TestFileStore {
    pub fn new(path: std::path::PathBuf) -> Self {
        Self { path, lock: std::sync::Mutex::new(()) }
    }

    fn read(&self) -> std::collections::BTreeMap<String, String> {
        std::fs::read_to_string(&self.path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn write(&self, m: &std::collections::BTreeMap<String, String>) -> Result<(), SecretError> {
        let tmp = self.path.with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec(m).unwrap_or_default()).map_err(|e| SecretError::Keychain(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &self.path).map_err(|e| SecretError::Keychain(e.to_string()))
    }
}

impl SecretStore for TestFileStore {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        check_name(name)?;
        let _g = self.lock.lock().unwrap();
        Ok(self.read().get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        check_name(name)?;
        if value.is_empty() {
            return Err(SecretError::Empty);
        }
        let _g = self.lock.lock().unwrap();
        let mut m = self.read();
        m.insert(name.into(), value.into());
        self.write(&m)
    }
    fn delete(&self, name: &str) -> Result<bool, SecretError> {
        check_name(name)?;
        let _g = self.lock.lock().unwrap();
        let mut m = self.read();
        let had = m.remove(name).is_some();
        self.write(&m)?;
        Ok(had)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked() {
        for ok in [names::NOTION_TOKEN, names::GOOGLE_REFRESH_TOKEN, "a1"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "a", "Notion", "1abc", "a b", "a/b", &"a".repeat(65)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn memory_store_behaves_like_the_keychain() {
        let s = MemoryStore::default();
        assert_eq!(s.get("notion.token").unwrap(), None);
        assert!(matches!(s.set("notion.token", ""), Err(SecretError::Empty)));
        s.set("notion.token", "secret_x").unwrap();
        assert!(s.has("notion.token").unwrap());
        assert!(s.delete("notion.token").unwrap());
        assert!(!s.delete("notion.token").unwrap());
        assert!(s.get("../x").is_err());
    }
}
