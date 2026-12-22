//! Tianqi AI Gateway service library.
//!
//! This crate provides the management control plane, current model assets,
//! local asset snapshots, the Anthropic-compatible Messages data plane, and the
//! controlled read-only MCP data plane. The Messages data plane forwards to both
//! Anthropic Messages and OpenAI Compatible (Chat Completions) upstreams.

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
