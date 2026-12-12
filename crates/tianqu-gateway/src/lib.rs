//! Tianqu AI Gateway service library.
//!
//! This crate currently provides the executable service baseline. Model
//! routing, MCP adaptation, authorization, and persistent storage are added
//! only after their dedicated compatibility and security spikes.

mod adapter;
mod application;
mod domain;

pub mod app;
pub mod config;
pub mod state;
pub mod telemetry;
#[doc(hidden)]
pub mod test_support;

/// Public facade for the management control-plane router.
pub mod control {
    pub mod router {
        pub use crate::adapter::inbound::http::control::router::router;
    }
}

/// Public facade for the gateway's OpenAPI document.
pub mod openapi {
    pub use crate::adapter::inbound::http::openapi::document;
}

/// Public facade for HTTP router construction.
pub mod router {
    pub use crate::adapter::inbound::http::router::{build_router, build_router_with_docs};
}
