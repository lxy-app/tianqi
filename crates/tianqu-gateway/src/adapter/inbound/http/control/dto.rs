use serde::Serialize;
use utoipa::ToSchema;

use crate::application::control::OverviewView;

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct OverviewResponse {
    service: &'static str,
    version: &'static str,
    status: &'static str,
    ready: bool,
}

impl From<OverviewView> for OverviewResponse {
    fn from(view: OverviewView) -> Self {
        Self {
            service: view.service,
            version: view.version,
            status: view.status,
            ready: view.ready,
        }
    }
}
