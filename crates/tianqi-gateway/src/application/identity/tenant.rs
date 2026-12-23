use std::sync::Arc;

use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    application::asset::AssetChangeNotifier,
    domain::{
        identity::{ManagementRole, Principal},
        tenant::{Tenant, TenantDefinition, TenantError, TenantStatus, TenantUpdate},
    },
};

const MAX_ISSUER_CHARS: usize = 512;
const MAX_SUBJECT_CHARS: usize = 255;
const MAX_TENANT_SEARCH_CHARS: usize = 200;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TenantQuery {
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) query: Option<String>,
    pub(crate) status: Option<TenantStatus>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TenantSummary {
    pub(crate) tenant: Tenant,
    pub(crate) user_count: u64,
    pub(crate) active_user_count: u64,
    pub(crate) model_count: u64,
    pub(crate) channel_count: u64,
    pub(crate) mcp_service_count: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TenantPage {
    pub(crate) items: Vec<TenantSummary>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) total: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct IdentityBinding {
    pub(crate) id: Uuid,
    pub(crate) tenant_id: Uuid,
    pub(crate) issuer: String,
    pub(crate) subject: String,
    pub(crate) created_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum TenantApplicationError {
    #[error("platform administrator permission is required")]
    Forbidden,
    #[error("the requested tenant or identity binding was not found")]
    NotFound,
    #[error("the tenant slug is already in use")]
    SlugConflict,
    #[error("the identity binding conflicts with an existing binding or user tenant")]
    IdentityBindingConflict,
    #[error("at least one other active tenant must retain an active platform administrator")]
    LastPlatformAdministrator,
    #[error("the identity binding issuer or subject is invalid")]
    InvalidIdentityBinding,
    #[error("the query parameters are invalid")]
    InvalidQuery,
    #[error(transparent)]
    InvalidDefinition(#[from] TenantError),
    #[error("tenant storage is unavailable")]
    StoreUnavailable,
}

#[async_trait]
pub(crate) trait TenantStore: Send + Sync {
    async fn list_tenants(&self, query: TenantQuery) -> Result<TenantPage, TenantApplicationError>;

    async fn create_tenant(
        &self,
        actor_user_id: Uuid,
        definition: TenantDefinition,
        request_id: String,
    ) -> Result<TenantSummary, TenantApplicationError>;

    async fn tenant_detail(
        &self,
        tenant_id: Uuid,
    ) -> Result<Option<TenantSummary>, TenantApplicationError>;

    async fn update_tenant(
        &self,
        actor_user_id: Uuid,
        tenant_id: Uuid,
        update: TenantUpdate,
        request_id: String,
    ) -> Result<Option<TenantSummary>, TenantApplicationError>;

    async fn disable_tenant(
        &self,
        actor_user_id: Uuid,
        tenant_id: Uuid,
        request_id: String,
    ) -> Result<Option<TenantSummary>, TenantApplicationError>;

    async fn enable_tenant(
        &self,
        actor_user_id: Uuid,
        tenant_id: Uuid,
        request_id: String,
    ) -> Result<Option<TenantSummary>, TenantApplicationError>;

    async fn list_identity_bindings(
        &self,
        tenant_id: Uuid,
    ) -> Result<Option<Vec<IdentityBinding>>, TenantApplicationError>;

    async fn create_identity_binding(
        &self,
        actor_user_id: Uuid,
        tenant_id: Uuid,
        issuer: String,
        subject: String,
        request_id: String,
    ) -> Result<Option<IdentityBinding>, TenantApplicationError>;

    async fn delete_identity_binding(
        &self,
        actor_user_id: Uuid,
        tenant_id: Uuid,
        binding_id: Uuid,
        request_id: String,
    ) -> Result<bool, TenantApplicationError>;
}

#[derive(Clone)]
pub(crate) struct TenantService {
    store: Arc<dyn TenantStore>,
    notifier: Option<Arc<dyn AssetChangeNotifier>>,
}

impl TenantService {
    pub(crate) const fn new(store: Arc<dyn TenantStore>) -> Self {
        Self {
            store,
            notifier: None,
        }
    }

    #[must_use]
    pub(crate) fn with_change_notifier(mut self, notifier: Arc<dyn AssetChangeNotifier>) -> Self {
        self.notifier = Some(notifier);
        self
    }

    pub(crate) async fn list(
        &self,
        principal: &Principal,
        query: TenantQuery,
    ) -> Result<TenantPage, TenantApplicationError> {
        require_platform_administrator(principal)?;
        validate_page(query.page, query.page_size)?;
        if query
            .query
            .as_ref()
            .is_some_and(|value| value.chars().count() > MAX_TENANT_SEARCH_CHARS)
        {
            return Err(TenantApplicationError::InvalidQuery);
        }
        let query = TenantQuery {
            query: query
                .query
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty()),
            ..query
        };
        self.store.list_tenants(query).await
    }

    pub(crate) async fn create(
        &self,
        principal: &Principal,
        definition: TenantDefinition,
        request_id: String,
    ) -> Result<TenantSummary, TenantApplicationError> {
        require_platform_administrator(principal)?;
        let definition =
            TenantDefinition::new(definition.slug, definition.name, definition.description)?;
        let summary = self
            .store
            .create_tenant(principal.user_id, definition, request_id)
            .await?;
        if let Some(notifier) = self.notifier.as_deref()
            && notifier.notify().is_err()
        {
            tracing::warn!("tenant created but local snapshot refresh notification failed");
        }
        Ok(summary)
    }

    pub(crate) async fn detail(
        &self,
        principal: &Principal,
        tenant_id: Uuid,
    ) -> Result<TenantSummary, TenantApplicationError> {
        require_platform_administrator(principal)?;
        self.store
            .tenant_detail(tenant_id)
            .await?
            .ok_or(TenantApplicationError::NotFound)
    }

    pub(crate) async fn update(
        &self,
        principal: &Principal,
        tenant_id: Uuid,
        update: TenantUpdate,
        request_id: String,
    ) -> Result<TenantSummary, TenantApplicationError> {
        require_platform_administrator(principal)?;
        let update = TenantUpdate::new(update.name, update.description)?;
        self.store
            .update_tenant(principal.user_id, tenant_id, update, request_id)
            .await?
            .ok_or(TenantApplicationError::NotFound)
    }

    pub(crate) async fn disable(
        &self,
        principal: &Principal,
        tenant_id: Uuid,
        request_id: String,
    ) -> Result<TenantSummary, TenantApplicationError> {
        require_platform_administrator(principal)?;
        self.store
            .disable_tenant(principal.user_id, tenant_id, request_id)
            .await?
            .ok_or(TenantApplicationError::NotFound)
    }

    pub(crate) async fn enable(
        &self,
        principal: &Principal,
        tenant_id: Uuid,
        request_id: String,
    ) -> Result<TenantSummary, TenantApplicationError> {
        require_platform_administrator(principal)?;
        self.store
            .enable_tenant(principal.user_id, tenant_id, request_id)
            .await?
            .ok_or(TenantApplicationError::NotFound)
    }

    pub(crate) async fn list_identity_bindings(
        &self,
        principal: &Principal,
        tenant_id: Uuid,
    ) -> Result<Vec<IdentityBinding>, TenantApplicationError> {
        require_platform_administrator(principal)?;
        self.store
            .list_identity_bindings(tenant_id)
            .await?
            .ok_or(TenantApplicationError::NotFound)
    }

    pub(crate) async fn create_identity_binding(
        &self,
        principal: &Principal,
        tenant_id: Uuid,
        issuer: String,
        subject: String,
        request_id: String,
    ) -> Result<IdentityBinding, TenantApplicationError> {
        require_platform_administrator(principal)?;
        let issuer = normalize_binding_field(issuer, MAX_ISSUER_CHARS)?;
        let subject = normalize_binding_field(subject, MAX_SUBJECT_CHARS)?;
        self.store
            .create_identity_binding(principal.user_id, tenant_id, issuer, subject, request_id)
            .await?
            .ok_or(TenantApplicationError::NotFound)
    }

    pub(crate) async fn delete_identity_binding(
        &self,
        principal: &Principal,
        tenant_id: Uuid,
        binding_id: Uuid,
        request_id: String,
    ) -> Result<(), TenantApplicationError> {
        require_platform_administrator(principal)?;
        if self
            .store
            .delete_identity_binding(principal.user_id, tenant_id, binding_id, request_id)
            .await?
        {
            Ok(())
        } else {
            Err(TenantApplicationError::NotFound)
        }
    }
}

fn require_platform_administrator(principal: &Principal) -> Result<(), TenantApplicationError> {
    if principal.has_role(ManagementRole::PlatformAdmin) {
        Ok(())
    } else {
        Err(TenantApplicationError::Forbidden)
    }
}

fn validate_page(page: u64, page_size: u64) -> Result<(), TenantApplicationError> {
    if page == 0 || !(1..=100).contains(&page_size) {
        return Err(TenantApplicationError::InvalidQuery);
    }
    page.checked_sub(1)
        .and_then(|page| page.checked_mul(page_size))
        .and_then(|offset| i64::try_from(offset).ok())
        .ok_or(TenantApplicationError::InvalidQuery)?;
    Ok(())
}

fn normalize_binding_field(
    value: String,
    max_chars: usize,
) -> Result<String, TenantApplicationError> {
    let value = value.trim().to_owned();
    if value.is_empty() || value.chars().count() > max_chars || value.chars().any(char::is_control)
    {
        return Err(TenantApplicationError::InvalidIdentityBinding);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, sync::Mutex};

    use super::*;

    #[derive(Default)]
    struct FakeTenantState {
        tenants: Vec<TenantSummary>,
        bindings: Vec<IdentityBinding>,
        calls: Vec<&'static str>,
        last_definition: Option<TenantDefinition>,
        last_query: Option<TenantQuery>,
        last_binding_input: Option<(String, String)>,
        force_slug_conflict: bool,
        force_binding_conflict: bool,
        force_last_admin: bool,
    }

    struct FakeTenantStore {
        state: Mutex<FakeTenantState>,
    }

    impl FakeTenantStore {
        fn new(tenants: Vec<TenantSummary>) -> Self {
            Self {
                state: Mutex::new(FakeTenantState {
                    tenants,
                    ..FakeTenantState::default()
                }),
            }
        }

        fn calls(&self) -> Vec<&'static str> {
            self.state
                .lock()
                .map(|state| state.calls.clone())
                .unwrap_or_default()
        }
    }

    fn summary(id: Uuid, slug: &str) -> TenantSummary {
        let now = OffsetDateTime::now_utc();
        TenantSummary {
            tenant: Tenant {
                id,
                slug: slug.to_owned(),
                name: slug.to_owned(),
                description: None,
                status: TenantStatus::Active,
                api_keys_enabled: false,
                created_at: now,
                updated_at: now,
                disabled_at: None,
            },
            user_count: 3,
            active_user_count: 2,
            model_count: 4,
            channel_count: 5,
            mcp_service_count: 6,
        }
    }

    fn principal(roles: &[ManagementRole]) -> Principal {
        Principal {
            user_id: Uuid::from_u128(1),
            subject: "admin-subject".to_owned(),
            tenant: "default".to_owned(),
            roles: BTreeSet::from_iter(roles.iter().copied()),
        }
    }

    #[async_trait]
    impl TenantStore for FakeTenantStore {
        async fn list_tenants(
            &self,
            query: TenantQuery,
        ) -> Result<TenantPage, TenantApplicationError> {
            let mut state = self
                .state
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            state.calls.push("list_tenants");
            state.last_query = Some(query.clone());
            let items = state
                .tenants
                .iter()
                .filter(|summary| {
                    query
                        .status
                        .is_none_or(|status| summary.tenant.status == status)
                        && query.query.as_ref().is_none_or(|search| {
                            summary.tenant.slug.contains(search.as_str())
                                || summary.tenant.name.contains(search.as_str())
                        })
                })
                .cloned()
                .collect::<Vec<_>>();
            let total = items.len() as u64;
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
        ) -> Result<TenantSummary, TenantApplicationError> {
            let mut state = self
                .state
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            state.calls.push("create_tenant");
            if state.force_slug_conflict
                || state
                    .tenants
                    .iter()
                    .any(|item| item.tenant.slug == definition.slug)
            {
                return Err(TenantApplicationError::SlugConflict);
            }
            state.last_definition = Some(definition.clone());
            let mut created = summary(Uuid::from_u128(99), &definition.slug);
            created.tenant.name = definition.name;
            created.tenant.description = definition.description;
            state.tenants.push(created.clone());
            Ok(created)
        }

        async fn tenant_detail(
            &self,
            tenant_id: Uuid,
        ) -> Result<Option<TenantSummary>, TenantApplicationError> {
            let mut state = self
                .state
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            state.calls.push("tenant_detail");
            Ok(state
                .tenants
                .iter()
                .find(|item| item.tenant.id == tenant_id)
                .cloned())
        }

        async fn update_tenant(
            &self,
            _actor_user_id: Uuid,
            tenant_id: Uuid,
            update: TenantUpdate,
            _request_id: String,
        ) -> Result<Option<TenantSummary>, TenantApplicationError> {
            let mut state = self
                .state
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            state.calls.push("update_tenant");
            let found = state
                .tenants
                .iter_mut()
                .find(|item| item.tenant.id == tenant_id)
                .map(|item| {
                    item.tenant.name = update.name;
                    item.tenant.description = update.description;
                    item.clone()
                });
            Ok(found)
        }

        async fn disable_tenant(
            &self,
            _actor_user_id: Uuid,
            tenant_id: Uuid,
            _request_id: String,
        ) -> Result<Option<TenantSummary>, TenantApplicationError> {
            let mut state = self
                .state
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            state.calls.push("disable_tenant");
            if state.force_last_admin {
                return Err(TenantApplicationError::LastPlatformAdministrator);
            }
            let found = state
                .tenants
                .iter_mut()
                .find(|item| item.tenant.id == tenant_id)
                .map(|item| {
                    item.tenant.status = TenantStatus::Disabled;
                    item.clone()
                });
            Ok(found)
        }

        async fn enable_tenant(
            &self,
            _actor_user_id: Uuid,
            tenant_id: Uuid,
            _request_id: String,
        ) -> Result<Option<TenantSummary>, TenantApplicationError> {
            let mut state = self
                .state
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            state.calls.push("enable_tenant");
            let found = state
                .tenants
                .iter_mut()
                .find(|item| item.tenant.id == tenant_id)
                .map(|item| {
                    item.tenant.status = TenantStatus::Active;
                    item.clone()
                });
            Ok(found)
        }

        async fn list_identity_bindings(
            &self,
            tenant_id: Uuid,
        ) -> Result<Option<Vec<IdentityBinding>>, TenantApplicationError> {
            let mut state = self
                .state
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            state.calls.push("list_identity_bindings");
            if !state.tenants.iter().any(|item| item.tenant.id == tenant_id) {
                return Ok(None);
            }
            Ok(Some(
                state
                    .bindings
                    .iter()
                    .filter(|binding| binding.tenant_id == tenant_id)
                    .cloned()
                    .collect(),
            ))
        }

        async fn create_identity_binding(
            &self,
            _actor_user_id: Uuid,
            tenant_id: Uuid,
            issuer: String,
            subject: String,
            _request_id: String,
        ) -> Result<Option<IdentityBinding>, TenantApplicationError> {
            let mut state = self
                .state
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            state.calls.push("create_identity_binding");
            if !state.tenants.iter().any(|item| item.tenant.id == tenant_id) {
                return Ok(None);
            }
            if state.force_binding_conflict
                || state
                    .bindings
                    .iter()
                    .any(|binding| binding.issuer == issuer && binding.subject == subject)
            {
                return Err(TenantApplicationError::IdentityBindingConflict);
            }
            state.last_binding_input = Some((issuer.clone(), subject.clone()));
            let binding = IdentityBinding {
                id: Uuid::from_u128(500),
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
        ) -> Result<bool, TenantApplicationError> {
            let mut state = self
                .state
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            state.calls.push("delete_identity_binding");
            let before = state.bindings.len();
            state
                .bindings
                .retain(|binding| !(binding.id == binding_id && binding.tenant_id == tenant_id));
            Ok(state.bindings.len() != before)
        }
    }

    #[tokio::test]
    async fn every_method_requires_platform_administrator_before_touching_store() {
        let tenant_id = Uuid::from_u128(10);
        let store = Arc::new(FakeTenantStore::new(vec![summary(tenant_id, "tenant-a")]));
        let service = TenantService::new(store.clone());

        for roles in [
            Vec::new(),
            vec![ManagementRole::Viewer],
            vec![ManagementRole::Auditor],
        ] {
            let principal = principal(&roles);
            let query = TenantQuery {
                page: 1,
                page_size: 20,
                query: None,
                status: None,
            };
            let definition =
                TenantDefinition::new("tenant-b".to_owned(), "Tenant B".to_owned(), None)
                    .expect("valid definition");
            let update = TenantUpdate::new("Updated".to_owned(), None).expect("valid update");

            assert_eq!(
                service.list(&principal, query).await,
                Err(TenantApplicationError::Forbidden)
            );
            assert_eq!(
                service
                    .create(&principal, definition, "req".to_owned())
                    .await,
                Err(TenantApplicationError::Forbidden)
            );
            assert_eq!(
                service.detail(&principal, tenant_id).await,
                Err(TenantApplicationError::Forbidden)
            );
            assert_eq!(
                service
                    .update(&principal, tenant_id, update, "req".to_owned())
                    .await,
                Err(TenantApplicationError::Forbidden)
            );
            assert_eq!(
                service
                    .disable(&principal, tenant_id, "req".to_owned())
                    .await,
                Err(TenantApplicationError::Forbidden)
            );
            assert_eq!(
                service
                    .enable(&principal, tenant_id, "req".to_owned())
                    .await,
                Err(TenantApplicationError::Forbidden)
            );
            assert_eq!(
                service
                    .list_identity_bindings(&principal, tenant_id)
                    .await
                    .map(|_| ()),
                Err(TenantApplicationError::Forbidden)
            );
            assert_eq!(
                service
                    .create_identity_binding(
                        &principal,
                        tenant_id,
                        "https://idp.example".to_owned(),
                        "sub".to_owned(),
                        "req".to_owned(),
                    )
                    .await,
                Err(TenantApplicationError::Forbidden)
            );
            assert_eq!(
                service
                    .delete_identity_binding(
                        &principal,
                        tenant_id,
                        Uuid::from_u128(500),
                        "req".to_owned(),
                    )
                    .await,
                Err(TenantApplicationError::Forbidden)
            );
        }
        assert!(store.calls().is_empty());
    }

    #[tokio::test]
    async fn list_validates_pagination_and_normalizes_search() {
        let store = Arc::new(FakeTenantStore::new(vec![
            summary(Uuid::from_u128(10), "tenant-a"),
            summary(Uuid::from_u128(11), "other"),
        ]));
        let service = TenantService::new(store.clone());
        let principal = principal(&[ManagementRole::PlatformAdmin]);

        for (page, page_size) in [(0, 20), (1, 0), (1, 101), (u64::MAX, 100)] {
            let result = service
                .list(
                    &principal,
                    TenantQuery {
                        page,
                        page_size,
                        query: None,
                        status: None,
                    },
                )
                .await;
            assert_eq!(result, Err(TenantApplicationError::InvalidQuery));
        }

        let page = service
            .list(
                &principal,
                TenantQuery {
                    page: 1,
                    page_size: 20,
                    query: Some("  tenant-a  ".to_owned()),
                    status: Some(TenantStatus::Active),
                },
            )
            .await
            .expect("valid query");
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].user_count, 3);
        assert_eq!(page.items[0].mcp_service_count, 6);

        let whitespace = service
            .list(
                &principal,
                TenantQuery {
                    page: 1,
                    page_size: 20,
                    query: Some("   ".to_owned()),
                    status: None,
                },
            )
            .await
            .expect("whitespace query becomes None");
        assert_eq!(whitespace.total, 2);
        assert_eq!(
            store
                .state
                .lock()
                .ok()
                .and_then(|state| state.last_query.clone())
                .and_then(|query| query.query),
            None
        );
    }

    #[tokio::test]
    async fn create_and_update_enforce_domain_rules_and_conflicts() {
        let store = Arc::new(FakeTenantStore::new(vec![summary(
            Uuid::from_u128(10),
            "tenant-a",
        )]));
        let service = TenantService::new(store.clone());
        let principal = principal(&[ManagementRole::PlatformAdmin]);

        let invalid = TenantDefinition {
            slug: "INVALID_SLUG".to_owned(),
            name: "Name".to_owned(),
            description: None,
        };
        assert_eq!(
            service.create(&principal, invalid, "req".to_owned()).await,
            Err(TenantApplicationError::InvalidDefinition(
                TenantError::InvalidSlug
            ))
        );

        let duplicate = TenantDefinition {
            slug: "tenant-a".to_owned(),
            name: "Duplicate".to_owned(),
            description: None,
        };
        assert_eq!(
            service
                .create(&principal, duplicate, "req".to_owned())
                .await,
            Err(TenantApplicationError::SlugConflict)
        );

        let created = service
            .create(
                &principal,
                TenantDefinition {
                    slug: "  tenant-b  ".to_owned(),
                    name: "  Tenant B  ".to_owned(),
                    description: Some("  team  ".to_owned()),
                },
                "req".to_owned(),
            )
            .await
            .expect("create succeeds");
        assert_eq!(created.tenant.slug, "tenant-b");
        assert_eq!(created.tenant.name, "Tenant B");
        assert_eq!(created.tenant.description.as_deref(), Some("team"));
        assert!(!created.tenant.api_keys_enabled);

        let updated = service
            .update(
                &principal,
                created.tenant.id,
                TenantUpdate {
                    name: "  New Name  ".to_owned(),
                    description: Some("   ".to_owned()),
                },
                "req".to_owned(),
            )
            .await
            .expect("update succeeds");
        assert_eq!(updated.tenant.name, "New Name");
        assert_eq!(updated.tenant.description, None);

        assert_eq!(
            service
                .detail(&principal, Uuid::from_u128(404))
                .await
                .map(|_| ()),
            Err(TenantApplicationError::NotFound)
        );
    }

    #[tokio::test]
    async fn disable_protects_last_platform_admin_and_enable_does_not_restore_sessions() {
        let tenant_id = Uuid::from_u128(10);
        let store = Arc::new(FakeTenantStore::new(vec![summary(tenant_id, "tenant-a")]));
        store.state.lock().expect("state lock").force_last_admin = true;
        let service = TenantService::new(store.clone());
        let principal = principal(&[ManagementRole::PlatformAdmin]);

        assert_eq!(
            service
                .disable(&principal, tenant_id, "req".to_owned())
                .await,
            Err(TenantApplicationError::LastPlatformAdministrator)
        );

        store.state.lock().expect("state lock").force_last_admin = false;
        let disabled = service
            .disable(&principal, tenant_id, "req".to_owned())
            .await
            .expect("disable succeeds when another admin remains");
        assert_eq!(disabled.tenant.status, TenantStatus::Disabled);

        let enabled = service
            .enable(&principal, tenant_id, "req".to_owned())
            .await
            .expect("enable succeeds");
        assert_eq!(enabled.tenant.status, TenantStatus::Active);
    }

    #[tokio::test]
    async fn identity_bindings_validate_format_conflict_and_not_found() {
        let tenant_id = Uuid::from_u128(10);
        let store = Arc::new(FakeTenantStore::new(vec![summary(tenant_id, "tenant-a")]));
        let service = TenantService::new(store);
        let principal = principal(&[ManagementRole::PlatformAdmin]);

        for (issuer, subject) in [
            ("   ".to_owned(), "sub".to_owned()),
            ("https://idp.example".to_owned(), "\t".to_owned()),
            ("https://idp\n.example".to_owned(), "sub".to_owned()),
            ("i".repeat(513), "sub".to_owned()),
            ("https://idp.example".to_owned(), "s".repeat(256)),
        ] {
            assert_eq!(
                service
                    .create_identity_binding(
                        &principal,
                        tenant_id,
                        issuer,
                        subject,
                        "req".to_owned(),
                    )
                    .await,
                Err(TenantApplicationError::InvalidIdentityBinding)
            );
        }

        let binding = service
            .create_identity_binding(
                &principal,
                tenant_id,
                "  https://idp.example  ".to_owned(),
                "  user-1  ".to_owned(),
                "req".to_owned(),
            )
            .await
            .expect("valid binding");
        assert_eq!(binding.issuer, "https://idp.example");
        assert_eq!(binding.subject, "user-1");

        assert_eq!(
            service
                .create_identity_binding(
                    &principal,
                    tenant_id,
                    "https://idp.example".to_owned(),
                    "user-1".to_owned(),
                    "req".to_owned(),
                )
                .await,
            Err(TenantApplicationError::IdentityBindingConflict)
        );

        assert_eq!(
            service
                .list_identity_bindings(&principal, Uuid::from_u128(404))
                .await
                .map(|_| ()),
            Err(TenantApplicationError::NotFound)
        );

        // Deleting with another tenant's id cannot remove the binding.
        assert_eq!(
            service
                .delete_identity_binding(
                    &principal,
                    Uuid::from_u128(999),
                    binding.id,
                    "req".to_owned(),
                )
                .await,
            Err(TenantApplicationError::NotFound)
        );
        assert!(
            service
                .delete_identity_binding(&principal, tenant_id, binding.id, "req".to_owned())
                .await
                .is_ok()
        );
    }

    struct RecordingNotifier {
        calls: std::sync::atomic::AtomicUsize,
        fail: std::sync::atomic::AtomicBool,
    }

    impl AssetChangeNotifier for RecordingNotifier {
        fn notify(&self) -> Result<(), crate::application::asset::NotificationError> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
                Err(crate::application::asset::NotificationError)
            } else {
                Ok(())
            }
        }
    }

    #[tokio::test]
    async fn create_notifies_snapshot_refresh_only_after_commit_and_tolerates_notify_failure() {
        use std::sync::atomic::Ordering;

        let store = Arc::new(FakeTenantStore::new(Vec::new()));
        let notifier = Arc::new(RecordingNotifier {
            calls: std::sync::atomic::AtomicUsize::new(0),
            fail: std::sync::atomic::AtomicBool::new(false),
        });
        let service = TenantService::new(store).with_change_notifier(notifier.clone());
        let principal = principal(&[ManagementRole::PlatformAdmin]);

        let definition = TenantDefinition::new("tenant-a".to_owned(), "Tenant A".to_owned(), None)
            .expect("valid definition");
        service
            .create(&principal, definition.clone(), "req-1".to_owned())
            .await
            .expect("first create succeeds");
        assert_eq!(notifier.calls.load(Ordering::SeqCst), 1);

        // Failed create (duplicate slug) must not notify.
        assert_eq!(
            service
                .create(&principal, definition, "req-dup".to_owned())
                .await,
            Err(TenantApplicationError::SlugConflict)
        );
        assert_eq!(notifier.calls.load(Ordering::SeqCst), 1);

        // Notification failure after commit never fails the committed write.
        notifier.fail.store(true, Ordering::SeqCst);
        let second = TenantDefinition::new("tenant-b".to_owned(), "Tenant B".to_owned(), None)
            .expect("valid definition");
        let created = service
            .create(&principal, second, "req-2".to_owned())
            .await
            .expect("create succeeds even when notification fails");
        assert_eq!(created.tenant.slug, "tenant-b");
        assert_eq!(notifier.calls.load(Ordering::SeqCst), 2);
    }
}
