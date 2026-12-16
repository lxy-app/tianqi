//! Tianqu AI Gateway service library.
//!
//! This crate provides the management control plane, versioned model assets,
//! and local asset snapshots. Provider forwarding, MCP adaptation, data-plane
//! authorization, and credential resolution remain separate capabilities.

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
