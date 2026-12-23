//! Standalone in-memory tenant store fake for tenant HTTP contract tests.
//!
//! Wired into an isolated [`AppState`] only via `authenticated_tenant_state`;
//! never part of the production composition root.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    application::identity::tenant::{
        IdentityBinding, TenantApplicationError, TenantPage, TenantQuery, TenantService,
        TenantStore, TenantSummary,
    },
    domain::tenant::{Tenant, TenantDefinition, TenantStatus, TenantUpdate},
    state::AppState,
};

type StoreResult<T> = Result<T, TenantApplicationError>;

const DEFAULT_TENANT_ID: u128 = 1;
const FIRST_GENERATED_TENANT_ID: u128 = 0x2000;
const FIRST_GENERATED_BINDING_ID: u128 = 0xB000;

struct MemoryTenantUser {
    user_id: Uuid,
    tenant_id: Uuid,
    issuer: String,
    subject: String,
    active: bool,
    platform_admin: bool,
}

#[derive(Default)]
struct MemoryTenantData {
    tenants: BTreeMap<Uuid, Tenant>,
    users: Vec<MemoryTenantUser>,
    bindings: Vec<IdentityBinding>,
    active_session_user_ids: Vec<Uuid>,
    next_tenant_id: u128,
    next_binding_id: u128,
}

pub(crate) struct MemoryTenantStore {
    state: Mutex<MemoryTenantData>,
}

impl MemoryTenantStore {
    fn new(roles: &[&str]) -> Self {
        let now = OffsetDateTime::now_utc();
        let default_id = Uuid::from_u128(DEFAULT_TENANT_ID);
        let platform_admin = roles.contains(&"platform_admin");
        let current_user_id = Uuid::from_u128(0x1000);
        let default_tenant = Tenant {
            id: default_id,
            slug: "default".to_owned(),
            name: "default".to_owned(),
            description: None,
            status: TenantStatus::Active,
            api_keys_enabled: false,
            created_at: now,
            updated_at: now,
            disabled_at: None,
        };
        Self {
            state: Mutex::new(MemoryTenantData {
                tenants: BTreeMap::from([(default_id, default_tenant)]),
                users: vec![MemoryTenantUser {
                    user_id: current_user_id,
                    tenant_id: default_id,
                    issuer: "https://dex.example.test".to_owned(),
                    subject: "test-subject".to_owned(),
                    active: true,
                    platform_admin,
                }],
                bindings: Vec::new(),
                active_session_user_ids: vec![current_user_id],
                next_tenant_id: FIRST_GENERATED_TENANT_ID,
                next_binding_id: FIRST_GENERATED_BINDING_ID,
            }),
        }
    }
}

fn summary_for(state: &MemoryTenantData, tenant: &Tenant) -> TenantSummary {
    let mut user_count = 0_u64;
    let mut active_user_count = 0_u64;
    for user in state
        .users
        .iter()
        .filter(|user| user.tenant_id == tenant.id)
    {
        user_count += 1;
        if user.active {
            active_user_count += 1;
        }
    }
    TenantSummary {
        tenant: tenant.clone(),
        user_count,
        active_user_count,
        model_count: 0,
        channel_count: 0,
        mcp_service_count: 0,
    }
}

fn next_unique_id(state: &mut MemoryTenantData, binding: bool) -> Uuid {
    loop {
        let candidate = if binding {
            let id = Uuid::from_u128(state.next_binding_id);
            state.next_binding_id += 1;
            id
        } else {
            let id = Uuid::from_u128(state.next_tenant_id);
            state.next_tenant_id += 1;
            id
        };
        let used = if binding {
            state.bindings.iter().any(|item| item.id == candidate)
        } else {
            state.tenants.contains_key(&candidate)
        };
        if !used {
            return candidate;
        }
    }
}

#[async_trait]
impl TenantStore for MemoryTenantStore {
    async fn list_tenants(&self, query: TenantQuery) -> StoreResult<TenantPage> {
        let state = self
            .state
            .lock()
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let search = query.query.as_deref().map(str::to_lowercase);
        let mut matched = state
            .tenants
            .values()
            .filter(|tenant| query.status.is_none_or(|status| tenant.status == status))
            .filter(|tenant| {
                search.as_deref().is_none_or(|needle| {
                    tenant.slug.to_lowercase().contains(needle)
                        || tenant.name.to_lowercase().contains(needle)
                })
            })
            .map(|tenant| summary_for(&state, tenant))
            .collect::<Vec<_>>();
        matched.sort_by(|left, right| {
            right
                .tenant
                .created_at
                .cmp(&left.tenant.created_at)
                .then_with(|| right.tenant.id.cmp(&left.tenant.id))
        });
        let total = u64::try_from(matched.len()).unwrap_or(u64::MAX);
        let offset = query
            .page
            .checked_sub(1)
            .and_then(|page| page.checked_mul(query.page_size))
            .and_then(|offset| usize::try_from(offset).ok())
            .ok_or(TenantApplicationError::InvalidQuery)?;
        let limit =
            usize::try_from(query.page_size).map_err(|_| TenantApplicationError::InvalidQuery)?;
        let items = matched.into_iter().skip(offset).take(limit).collect();
        Ok(TenantPage {
            items,
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    async fn create_tenant(
        &self,
        _actor_user_id: Uuid,
        definition: TenantDefinition,
        _request_id: String,
    ) -> StoreResult<TenantSummary> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        if state
            .tenants
            .values()
            .any(|tenant| tenant.slug == definition.slug)
        {
            return Err(TenantApplicationError::SlugConflict);
        }
        let id = next_unique_id(&mut state, false);
        let now = OffsetDateTime::now_utc();
        let tenant = Tenant {
            id,
            slug: definition.slug,
            name: definition.name,
            description: definition.description,
            status: TenantStatus::Active,
            api_keys_enabled: false,
            created_at: now,
            updated_at: now,
            disabled_at: None,
        };
        let summary = summary_for(&state, &tenant);
        state.tenants.insert(id, tenant);
        Ok(summary)
    }

    async fn tenant_detail(&self, tenant_id: Uuid) -> StoreResult<Option<TenantSummary>> {
        let state = self
            .state
            .lock()
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        Ok(state
            .tenants
            .get(&tenant_id)
            .map(|tenant| summary_for(&state, tenant)))
    }

    async fn update_tenant(
        &self,
        _actor_user_id: Uuid,
        tenant_id: Uuid,
        update: TenantUpdate,
        _request_id: String,
    ) -> StoreResult<Option<TenantSummary>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let updated = {
            let Some(tenant) = state.tenants.get_mut(&tenant_id) else {
                return Ok(None);
            };
            tenant.name = update.name;
            tenant.description = update.description;
            tenant.updated_at = OffsetDateTime::now_utc();
            tenant.clone()
        };
        Ok(Some(summary_for(&state, &updated)))
    }

    async fn disable_tenant(
        &self,
        _actor_user_id: Uuid,
        tenant_id: Uuid,
        _request_id: String,
    ) -> StoreResult<Option<TenantSummary>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let Some(existing) = state.tenants.get(&tenant_id) else {
            return Ok(None);
        };
        if existing.status == TenantStatus::Disabled {
            let summary = summary_for(&state, existing);
            return Ok(Some(summary));
        }

        let target_active_admins = state
            .users
            .iter()
            .filter(|user| user.tenant_id == tenant_id && user.active && user.platform_admin)
            .count();
        let other_active_admins = state
            .users
            .iter()
            .filter(|user| {
                user.tenant_id != tenant_id
                    && user.active
                    && user.platform_admin
                    && state
                        .tenants
                        .get(&user.tenant_id)
                        .is_some_and(|tenant| tenant.status == TenantStatus::Active)
            })
            .count();
        if target_active_admins > 0 && other_active_admins == 0 {
            return Err(TenantApplicationError::LastPlatformAdministrator);
        }

        let now = OffsetDateTime::now_utc();
        let updated = {
            let tenant = state
                .tenants
                .get_mut(&tenant_id)
                .ok_or(TenantApplicationError::NotFound)?;
            tenant.status = TenantStatus::Disabled;
            tenant.disabled_at = Some(now);
            tenant.updated_at = now;
            tenant.clone()
        };

        // Revoke sessions of users in the disabled tenant; user status and roles
        // remain unchanged, and enabling the tenant later does not restore them.
        let tenant_user_ids: BTreeSet<Uuid> = state
            .users
            .iter()
            .filter(|user| user.tenant_id == tenant_id)
            .map(|user| user.user_id)
            .collect();
        state
            .active_session_user_ids
            .retain(|user_id| !tenant_user_ids.contains(user_id));

        Ok(Some(summary_for(&state, &updated)))
    }

    async fn enable_tenant(
        &self,
        _actor_user_id: Uuid,
        tenant_id: Uuid,
        _request_id: String,
    ) -> StoreResult<Option<TenantSummary>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let updated = {
            let Some(tenant) = state.tenants.get_mut(&tenant_id) else {
                return Ok(None);
            };
            if tenant.status == TenantStatus::Disabled {
                tenant.status = TenantStatus::Active;
                tenant.disabled_at = None;
                tenant.updated_at = OffsetDateTime::now_utc();
            }
            tenant.clone()
        };
        Ok(Some(summary_for(&state, &updated)))
    }

    async fn list_identity_bindings(
        &self,
        tenant_id: Uuid,
    ) -> StoreResult<Option<Vec<IdentityBinding>>> {
        let state = self
            .state
            .lock()
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        if !state.tenants.contains_key(&tenant_id) {
            return Ok(None);
        }
        let mut items = state
            .bindings
            .iter()
            .filter(|binding| binding.tenant_id == tenant_id)
            .cloned()
            .collect::<Vec<_>>();
        items.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        Ok(Some(items))
    }

    async fn create_identity_binding(
        &self,
        _actor_user_id: Uuid,
        tenant_id: Uuid,
        issuer: String,
        subject: String,
        _request_id: String,
    ) -> StoreResult<Option<IdentityBinding>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        if !state.tenants.contains_key(&tenant_id) {
            return Ok(None);
        }
        let duplicate_binding = state
            .bindings
            .iter()
            .any(|binding| binding.issuer == issuer && binding.subject == subject);
        let user_in_another_tenant = state.users.iter().any(|user| {
            user.issuer == issuer && user.subject == subject && user.tenant_id != tenant_id
        });
        if duplicate_binding || user_in_another_tenant {
            return Err(TenantApplicationError::IdentityBindingConflict);
        }
        let binding = IdentityBinding {
            id: next_unique_id(&mut state, true),
            tenant_id,
            issuer,
            subject,
            created_at: OffsetDateTime::now_utc(),
        };
        state.bindings.push(binding.clone());
        Ok(Some(binding))
    }

    async fn delete_identity_binding(
        &self,
        _actor_user_id: Uuid,
        tenant_id: Uuid,
        binding_id: Uuid,
        _request_id: String,
    ) -> StoreResult<bool> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let before = state.bindings.len();
        state
            .bindings
            .retain(|binding| !(binding.id == binding_id && binding.tenant_id == tenant_id));
        Ok(state.bindings.len() != before)
    }
}

/// Builds an authenticated `AppState` with a standalone in-memory `TenantStore`.
///
/// `default` (`Uuid::from_u128(1)`) starts active with `api_keys_enabled = false`
/// and owns the `authenticated_state` user (`user_count = 1`, active); that user
/// is a `platform_admin` when `roles` contains `"platform_admin"`.
#[doc(hidden)]
pub fn authenticated_tenant_state(roles: &[&str]) -> (AppState, String) {
    let (state, token) = super::authenticated_state(roles);
    let store = Arc::new(MemoryTenantStore::new(roles));
    let state = state.with_tenant_service(TenantService::new(store));
    (state, token)
}
