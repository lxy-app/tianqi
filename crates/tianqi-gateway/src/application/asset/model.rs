use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::asset::{Asset, AssetKind};

use super::ChannelCredentialStatus;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AssetStatusFilter {
    Enabled,
    Disabled,
}

#[derive(Clone, Debug)]
pub(crate) struct AssetListQuery {
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) query: Option<String>,
    pub(crate) status: Option<AssetStatusFilter>,
    pub(crate) model_id: Option<Uuid>,
    pub(crate) group_id: Option<Uuid>,
    pub(crate) tenant_id: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RouteScopeUpdate {
    Unspecified {
        priority: Option<u32>,
    },
    Explicit {
        group_id: Option<Uuid>,
        priority: Option<u32>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct AssetSummary {
    pub(crate) id: Uuid,
    pub(crate) tenant: String,
    pub(crate) kind: AssetKind,
    pub(crate) name: String,
    pub(crate) display_name: Option<String>,
    pub(crate) model_id: Option<Uuid>,
    pub(crate) group_id: Option<Uuid>,
    pub(crate) route_group_name: Option<String>,
    pub(crate) route_priority: Option<u32>,
    pub(crate) disabled_at: Option<OffsetDateTime>,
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
    pub(crate) changed: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct AuditContext {
    pub(crate) actor_user_id: Uuid,
    pub(crate) request_id: String,
}

#[derive(Clone, Debug)]
pub(crate) struct ChannelCredentialMutation {
    pub(crate) credential: ChannelCredentialStatus,
    pub(crate) changed: bool,
}
