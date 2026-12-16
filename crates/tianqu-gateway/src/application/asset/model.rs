use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::asset::{Asset, AssetDiff, AssetKind, ReviewState};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AssetStatusFilter {
    Draft,
    Published,
    Disabled,
}

#[derive(Clone, Debug)]
pub(crate) struct AssetListQuery {
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) query: Option<String>,
    pub(crate) status: Option<AssetStatusFilter>,
}

#[derive(Clone, Debug)]
pub(crate) struct AssetSummary {
    pub(crate) id: Uuid,
    pub(crate) kind: AssetKind,
    pub(crate) name: String,
    pub(crate) display_name: Option<String>,
    pub(crate) disabled_at: Option<OffsetDateTime>,
    pub(crate) current_version: Option<u64>,
    pub(crate) open_version: Option<u64>,
    pub(crate) open_state: Option<ReviewState>,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub(crate) struct AssetPage {
    pub(crate) items: Vec<AssetSummary>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) total: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct AssetMutation {
    pub(crate) asset: Asset,
    pub(crate) release_version: Option<u64>,
    pub(crate) changed: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DraftUpdateOptions {
    pub(crate) expected_open_version: Option<u64>,
    pub(crate) expected_source_state: ReviewState,
    pub(crate) preserve_provider_catalog: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct AssetDiffQuery {
    pub(crate) from_version: Option<u64>,
    pub(crate) to_version: Option<u64>,
}

#[derive(Clone, Debug)]
pub(crate) struct AssetDiffView {
    pub(crate) asset_id: Uuid,
    pub(crate) diff: AssetDiff,
}

#[derive(Clone, Debug)]
pub(crate) struct AuditContext {
    pub(crate) actor_user_id: Uuid,
    pub(crate) request_id: String,
}
