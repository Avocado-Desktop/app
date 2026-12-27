//! Where the system keeps keys for its programs. A profile with an account is opened by the key in there, unless it has a PIN.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use super::Key;

/// Clones are the same.
#[derive(Clone)]
pub enum Keyring {
    /// The one of the desktop.
    System,
    /// For tests.
    Memory(Arc<Mutex<HashMap<String, Vec<u8>>>>),
}
impl Keyring {
    pub fn in_memory() -> Self {
        Self::Memory(Arc::default())
    }

    /// Whether it is there at all.
    pub async fn is_there(&self) -> bool {
        match self {
            Self::Memory(_) => true,
            Self::System => system::is_there().await,
        }
    }
    /// Errors are fit to be shown. It may ask the listener to unlock it.
    pub async fn put(&self, profile: &str, name: &str, key: &Key) -> Result<(), String> {
        match self {
            Self::Memory(keys) => {
                keys.lock().unwrap_or_else(PoisonError::into_inner).insert(profile.into(), key.bytes().to_vec());
                Ok(())
            }
            Self::System => system::put(profile, name, key.bytes()).await,
        }
    }
    pub async fn get(&self, profile: &str) -> Result<Key, String> {
        let bytes = match self {
            Self::Memory(keys) => Ok(keys.lock().unwrap_or_else(PoisonError::into_inner).get(profile).cloned()),
            Self::System => system::get(profile).await,
        }?;
        bytes
            .and_then(|bytes| Key::from_bytes(&bytes))
            .ok_or_else(|| "The key of this profile isn’t in the system’s keyring any more.".into())
    }
    pub async fn forget(&self, profile: &str) {
        match self {
            Self::Memory(keys) => _ = keys.lock().unwrap_or_else(PoisonError::into_inner).remove(profile),
            Self::System => system::forget(profile).await,
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::time::Duration;

    use oo7::Keyring;
    use tokio::time::timeout;

    /// The listener may have to type a password into a prompt of the desktop.
    const PATIENCE: Duration = Duration::from_secs(60);
    const QUICK: Duration = Duration::from_secs(5);

    fn about(profile: &str) -> [(&'static str, &str); 2] {
        [("application", "io.github.avocado"), ("profile", profile)]
    }
    fn unexpected(error: impl std::fmt::Display) -> String {
        tracing::warn!("The keyring: {error}");
        "The system’s keyring can’t be used.".into()
    }
    async fn within<T>(work: impl Future<Output = Result<T, oo7::Error>>) -> Result<T, String> {
        match timeout(PATIENCE, work).await {
            Ok(done) => done.map_err(unexpected),
            Err(_) => Err("The system’s keyring is locked. Unlock it, then try again.".into()),
        }
    }

    pub async fn is_there() -> bool {
        timeout(QUICK, Keyring::new()).await.is_ok_and(|keyring| keyring.is_ok())
    }
    pub async fn put(profile: &str, name: &str, key: &[u8]) -> Result<(), String> {
        within(async {
            let keyring = Keyring::new().await?;
            keyring.unlock().await?;
            keyring.create_item(&format!("Avocado profile “{name}”"), &about(profile), key, true).await
        })
        .await
    }
    pub async fn get(profile: &str) -> Result<Option<Vec<u8>>, String> {
        within(async {
            let keyring = Keyring::new().await?;
            keyring.unlock().await?;
            match keyring.search_items(&about(profile)).await?.first() {
                Some(item) => Ok(Some(item.secret().await?.as_bytes().to_vec())),
                None => Ok(None),
            }
        })
        .await
    }
    pub async fn forget(profile: &str) {
        let done = within(async { Keyring::new().await?.delete(&about(profile)).await }).await;
        if done.is_err() {
            tracing::warn!("A key that is of no use any more stays in the keyring");
        }
    }
}
/// Not yet: there, a profile with an account needs a PIN.
#[cfg(not(target_os = "linux"))]
mod system {
    const NONE: &str = "There is no keyring for this system yet.";

    pub async fn is_there() -> bool {
        false
    }
    pub async fn put(_: &str, _: &str, _: &[u8]) -> Result<(), String> {
        Err(NONE.into())
    }
    pub async fn get(_: &str) -> Result<Option<Vec<u8>>, String> {
        Err(NONE.into())
    }
    pub async fn forget(_: &str) {}
}
