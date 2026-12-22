//! Where agent env values live: NOT the cache DB.
//!
//! An agent spec's `env` often holds API keys. The spec itself is stored as
//! JSON in `agent_specs`, but its env goes to `agent-env.json` beside the
//! database, written atomically with mode 0600, and is merged back when a
//! spec is read. Callers see whole specs and never know the difference.
//!
//! Specs saved by older versions still carry env in their row; the first
//! read moves it out (see `ReviewStore::list_agent_specs`).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use tandem_core::{Result, TandemError};

/// Agent name → its env vars.
pub(crate) type EnvMap = BTreeMap<String, BTreeMap<String, String>>;

/// The env file next to a database, or memory for in-memory caches.
#[derive(Debug)]
pub(crate) enum EnvStore {
    File(PathBuf),
    Memory(Mutex<EnvMap>),
}

impl EnvStore {
    /// `agent-env.json` in the same directory as `db`.
    pub(crate) fn beside(db: &std::path::Path) -> Self {
        Self::File(db.with_file_name("agent-env.json"))
    }

    pub(crate) fn memory() -> Self {
        Self::Memory(Mutex::new(EnvMap::new()))
    }

    fn load(&self) -> Result<EnvMap> {
        match self {
            Self::File(path) => match beagle_utils::fs::read_optional(path)? {
                Some(text) => Ok(serde_json::from_str(&text)?),
                None => Ok(EnvMap::new()),
            },
            Self::Memory(map) => Ok(map.lock().map_err(poisoned)?.clone()),
        }
    }

    fn save(&self, all: &EnvMap) -> Result<()> {
        match self {
            Self::File(path) => {
                let text = serde_json::to_string_pretty(all)?;
                beagle_utils::fs::write_atomic_with_mode(path, text.as_bytes(), 0o600)?;
                Ok(())
            }
            Self::Memory(map) => {
                *map.lock().map_err(poisoned)? = all.clone();
                Ok(())
            }
        }
    }

    /// The env for `agent` (empty when none is stored).
    pub(crate) fn get(&self, agent: &str) -> Result<BTreeMap<String, String>> {
        Ok(self.load()?.remove(agent).unwrap_or_default())
    }

    /// Stores (or, when empty, removes) the env for `agent`.
    pub(crate) fn set(&self, agent: &str, env: &BTreeMap<String, String>) -> Result<()> {
        let mut all = self.load()?;
        let changed = if env.is_empty() {
            all.remove(agent).is_some()
        } else {
            all.insert(agent.to_owned(), env.clone()).as_ref() != Some(env)
        };
        if changed {
            self.save(&all)?;
        }
        Ok(())
    }
}

fn poisoned<T>(_: T) -> TandemError {
    TandemError::Cache("agent env store lock poisoned".into())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn the_file_store_reads_back_what_another_handle_wrote() {
        let dir = std::env::temp_dir().join(format!("tandem-env-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("cache.db");
        EnvStore::beside(&db)
            .set("a", &env(&[("KEY", "v1")]))
            .unwrap();
        let reopened = EnvStore::beside(&db);
        assert_eq!(reopened.get("a").unwrap(), env(&[("KEY", "v1")]));
        assert!(reopened.get("b").unwrap().is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_unchanged_env_is_not_rewritten() {
        let dir = std::env::temp_dir().join(format!("tandem-env-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = EnvStore::beside(&dir.join("cache.db"));
        let file = dir.join("agent-env.json");
        // Removing an env that was never stored writes nothing at all.
        store.set("a", &BTreeMap::new()).unwrap();
        assert!(!file.exists());
        // A compact file (the store itself writes pretty JSON) survives a
        // set that changes nothing, byte for byte.
        let compact = r#"{"a":{"KEY":"v1"}}"#;
        std::fs::write(&file, compact).unwrap();
        store.set("a", &env(&[("KEY", "v1")])).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), compact);
        store.set("a", &env(&[("KEY", "v2")])).unwrap();
        assert_ne!(std::fs::read_to_string(&file).unwrap(), compact);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_poisoned_memory_store_reports_it() {
        let map = Mutex::new(EnvMap::new());
        let _ = std::panic::catch_unwind(|| {
            let _guard = map.lock().unwrap();
            panic!("poison the lock");
        });
        let store = EnvStore::Memory(map);
        let err = store.get("a").unwrap_err();
        assert_eq!(
            err.to_string(),
            "cache error: agent env store lock poisoned"
        );
        let err = store.save(&EnvMap::new()).unwrap_err();
        assert!(matches!(err, TandemError::Cache(_)));
    }
}
