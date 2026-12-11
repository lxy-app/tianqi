use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::application::control::ServiceMetadata;

/// Shared process state. Future asset and policy snapshots should use
/// immutable values with atomic replacement rather than per-request storage.
#[derive(Clone, Debug)]
pub struct AppState {
    ready: Arc<AtomicBool>,
    service_metadata: ServiceMetadata,
}

impl AppState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub(crate) const fn service_metadata(&self) -> ServiceMetadata {
        self.service_metadata
    }

    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub fn begin_shutdown(&self) {
        self.ready.store(false, Ordering::Release);
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            ready: Arc::new(AtomicBool::new(true)),
            service_metadata: ServiceMetadata::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ),
        }
    }
}
