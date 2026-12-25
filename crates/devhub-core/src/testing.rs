//! Test helpers (used by integration tests; not part of the app's behaviour).

use std::path::Path;
use std::sync::Arc;

use crate::{db, secrets, Core, Events};

/// A core on an in-memory DB (full schema) and in-memory secrets.
pub fn core() -> Arc<Core> {
    core_in(&std::env::temp_dir().join(format!("devhub-test-{}", uuid::Uuid::new_v4())))
}

/// Same, with attachments under `dir`.
pub fn core_in(dir: &Path) -> Arc<Core> {
    core_with(dir, crate::Services::default())
}

/// Same, with service endpoints (fakes).
pub fn core_with(dir: &Path, services: crate::Services) -> Arc<Core> {
    core_with_secrets(dir, services, Arc::new(secrets::MemoryStore::default()))
}

/// Same, with a secret store of the test's own (a locked keychain).
pub fn core_with_secrets(dir: &Path, services: crate::Services, store: Arc<dyn secrets::SecretStore>) -> Arc<Core> {
    Core::assemble(
        db::Db::memory().expect("memory db"),
        store,
        Events::new(),
        dir,
        &services,
    )
}
