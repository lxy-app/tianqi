use std::{sync::Arc, time::Duration};

use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    AccountModelPage, AccountModelQuery, AccountModelView, BalanceView, GovernanceStore,
    GroupMemberPage, GroupMemberQuery, GroupView, LlmError, MAX_MODEL_LIST_LIMIT, QuotaAdjustment,
    UsageBreakdownOrder, UsageBreakdownPage, UsageBreakdownQuery, UsageListFilter, UsageListQuery,
    UsagePage, UsageRange, UsageScope, UsageSummary, UsageSummaryQuery,
};
use crate::domain::{
    identity::{ManagementRole, Principal},
    pricing::Currency,
};

#[derive(Clone)]
pub(crate) struct GovernanceService {
    store: Arc<dyn GovernanceStore>,
}

// Analytics share the gateway's PostgreSQL pool with the data plane. Bound a
// slow range query so a reporting request cannot wait indefinitely; dropping
// the query future also cancels its in-flight SQLx operation.
const USAGE_ANALYTICS_TIMEOUT: Duration = Duration::from_secs(5);

impl GovernanceService {
    pub(crate) const fn new(store: Arc<dyn GovernanceStore>) -> Self {
        Self { store }
    }

    pub(crate) async fn own_models(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<AccountModelView>, LlmError> {
        let mut models = self.store.account_models(user_id, None).await?;
        models.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(models)
    }

    pub(crate) async fn own_model_page(
        &self,
        user_id: Uuid,
        query: AccountModelQuery,
        route_group_id: Option<Uuid>,
    ) -> Result<AccountModelPage, LlmError> {
        validate_model_query(&query)?;
        let mut models = self.store.account_models(user_id, route_group_id).await?;
        models.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.id.cmp(&right.id))
        });
        paginate_models(models, query)
    }

    pub(crate) async fn own_api_key_policy(&self, user_id: Uuid) -> Result<bool, LlmError> {
        let policy = self.store.api_key_policy(user_id).await?;
        Ok(policy.tenant_enabled || policy.user_enabled)
    }

    pub(crate) async fn admin_user_api_key_policy(
        &self,
        principal: &Principal,
        target_user_id: Uuid,
    ) -> Result<bool, LlmError> {
        require_admin(principal)?;
        Ok(self
            .store
            .api_key_policy(target_user_id)
            .await?
            .user_enabled)
    }

    pub(crate) async fn admin_user_tenant_api_key_policy(
        &self,
        principal: &Principal,
        target_user_id: Uuid,
    ) -> Result<bool, LlmError> {
        require_admin(principal)?;
        Ok(self
            .store
            .api_key_policy(target_user_id)
            .await?
            .tenant_enabled)
    }

    pub(crate) async fn tenant_api_keys_enabled(&self) -> Result<bool, LlmError> {
        self.store.tenant_api_keys_enabled(None).await
    }

    pub(crate) async fn tenant_api_keys_enabled_for(
        &self,
        principal: &Principal,
        tenant_id: Uuid,
    ) -> Result<bool, LlmError> {
        require_admin(principal)?;
        self.store.tenant_api_keys_enabled(Some(tenant_id)).await
    }

    pub(crate) async fn set_tenant_api_keys_enabled(
        &self,
        principal: &Principal,
        enabled: bool,
        request_id: String,
    ) -> Result<(), LlmError> {
        require_admin(principal)?;
        self.store
            .set_tenant_api_keys_enabled(principal.user_id, None, enabled, request_id)
            .await
    }

    pub(crate) async fn set_tenant_api_keys_enabled_for(
        &self,
        principal: &Principal,
        tenant_id: Uuid,
        enabled: bool,
        request_id: String,
    ) -> Result<(), LlmError> {
        require_admin(principal)?;
        self.store
            .set_tenant_api_keys_enabled(principal.user_id, Some(tenant_id), enabled, request_id)
            .await
    }

    pub(crate) async fn set_user_api_keys_enabled(
        &self,
        principal: &Principal,
        target_user_id: Uuid,
        enabled: bool,
        request_id: String,
    ) -> Result<(), LlmError> {
        require_admin(principal)?;
        self.store
            .set_user_api_keys_enabled(principal.user_id, target_user_id, enabled, request_id)
            .await
    }

    pub(crate) async fn list_groups(
        &self,
        principal: &Principal,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<GroupView>, LlmError> {
        require_admin(principal)?;
        self.store.list_groups(tenant_id).await
    }

    pub(crate) async fn create_group(
        &self,
        principal: &Principal,
        name: &str,
        tenant_id: Option<Uuid>,
        request_id: String,
    ) -> Result<GroupView, LlmError> {
        require_admin(principal)?;
        let name = validate_group_name(name)?;
        self.store
            .create_group(principal.user_id, tenant_id, name, request_id)
            .await
    }

    pub(crate) async fn update_group(
        &self,
        principal: &Principal,
        group_id: Uuid,
        name: &str,
        request_id: String,
    ) -> Result<GroupView, LlmError> {
        require_admin(principal)?;
        let name = validate_group_name(name)?;
        self.store
            .update_group(principal.user_id, group_id, name, request_id)
            .await
    }

    pub(crate) async fn delete_group(
        &self,
        principal: &Principal,
        group_id: Uuid,
        request_id: String,
    ) -> Result<(), LlmError> {
        require_admin(principal)?;
        self.store
            .delete_group(principal.user_id, group_id, request_id)
            .await
    }

    pub(crate) async fn group_members(
        &self,
        principal: &Principal,
        group_id: Uuid,
        query: GroupMemberQuery,
    ) -> Result<GroupMemberPage, LlmError> {
        require_admin(principal)?;
        let query = validate_member_query(query)?;
        self.store.group_members(group_id, query).await
    }

    pub(crate) async fn replace_group_members(
        &self,
        principal: &Principal,
        group_id: Uuid,
        mut user_ids: Vec<Uuid>,
        request_id: String,
    ) -> Result<GroupView, LlmError> {
        require_admin(principal)?;
        user_ids.sort_unstable();
        user_ids.dedup();
        if user_ids.iter().any(Uuid::is_nil) || user_ids.len() > 1000 {
            return Err(LlmError::InvalidRequest);
        }
        self.store
            .replace_group_members(principal.user_id, group_id, user_ids, request_id)
            .await
    }

    pub(crate) async fn replace_group_models(
        &self,
        principal: &Principal,
        group_id: Uuid,
        mut model_ids: Vec<Uuid>,
        request_id: String,
    ) -> Result<GroupView, LlmError> {
        require_admin(principal)?;
        model_ids.sort_unstable();
        model_ids.dedup();
        if model_ids.iter().any(Uuid::is_nil) || model_ids.len() > 500 {
            return Err(LlmError::InvalidRequest);
        }
        self.store
            .replace_group_models(principal.user_id, group_id, model_ids, request_id)
            .await
    }

    pub(crate) async fn own_quota(&self, user_id: Uuid) -> Result<Vec<BalanceView>, LlmError> {
        self.store.quota(user_id).await
    }

    pub(crate) async fn admin_quota(
        &self,
        principal: &Principal,
        target_user_id: Uuid,
    ) -> Result<Vec<BalanceView>, LlmError> {
        require_reader(principal)?;
        self.store.quota(target_user_id).await
    }

    pub(crate) async fn adjust_quota(
        &self,
        principal: &Principal,
        target_user_id: Uuid,
        operation_id: Uuid,
        currency: Currency,
        delta_micros: i64,
        request_id: String,
    ) -> Result<Vec<BalanceView>, LlmError> {
        require_admin(principal)?;
        if operation_id.is_nil() || delta_micros == 0 {
            return Err(LlmError::InvalidRequest);
        }
        self.store
            .adjust_quota(QuotaAdjustment {
                actor_user_id: principal.user_id,
                target_user_id,
                operation_id,
                currency,
                delta_micros,
                request_id,
                created_at: OffsetDateTime::now_utc(),
            })
            .await
    }

    pub(crate) async fn own_usage(
        &self,
        user_id: Uuid,
        filter: UsageListFilter,
        page: u64,
        page_size: u64,
    ) -> Result<UsagePage, LlmError> {
        validate_page(page, page_size)?;
        filter.validate()?;
        self.store
            .usage(UsageListQuery {
                user_id,
                filter,
                page,
                page_size,
            })
            .await
    }

    pub(crate) async fn admin_usage(
        &self,
        principal: &Principal,
        target_user_id: Uuid,
        filter: UsageListFilter,
        page: u64,
        page_size: u64,
    ) -> Result<UsagePage, LlmError> {
        require_reader(principal)?;
        self.own_usage(target_user_id, filter, page, page_size)
            .await
    }

    /// The current user's own totals, buckets and per-model usage.
    pub(crate) async fn own_usage_summary(
        &self,
        user_id: Uuid,
        range: UsageRange,
    ) -> Result<UsageSummary, LlmError> {
        tokio::time::timeout(
            USAGE_ANALYTICS_TIMEOUT,
            self.store.usage_summary(UsageSummaryQuery {
                range,
                scope: UsageScope {
                    user_id: Some(user_id),
                    logical_model_id: None,
                    tenant_id: None,
                },
                include_models: true,
            }),
        )
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
    }

    /// Management totals and buckets. Per-model detail is served by the
    /// breakdown query so the summary stays cheap.
    pub(crate) async fn admin_usage_summary(
        &self,
        principal: &Principal,
        range: UsageRange,
        scope: UsageScope,
    ) -> Result<UsageSummary, LlmError> {
        require_reader(principal)?;
        scope.validate()?;
        tokio::time::timeout(
            USAGE_ANALYTICS_TIMEOUT,
            self.store.usage_summary(UsageSummaryQuery {
                range,
                scope,
                include_models: false,
            }),
        )
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
    }

    pub(crate) async fn admin_usage_breakdown(
        &self,
        principal: &Principal,
        query: UsageBreakdownQuery,
    ) -> Result<UsageBreakdownPage, LlmError> {
        require_reader(principal)?;
        validate_page(query.page, query.page_size)?;
        query.scope.validate()?;
        if query.order == UsageBreakdownOrder::Charged && query.currency.is_none() {
            return Err(LlmError::InvalidRequest);
        }
        tokio::time::timeout(USAGE_ANALYTICS_TIMEOUT, self.store.usage_breakdown(query))
            .await
            .map_err(|_| LlmError::StoreUnavailable)?
    }
}

fn require_admin(principal: &Principal) -> Result<(), LlmError> {
    if principal.has_role(ManagementRole::PlatformAdmin) {
        Ok(())
    } else {
        Err(LlmError::Forbidden)
    }
}

fn require_reader(principal: &Principal) -> Result<(), LlmError> {
    if principal.has_role(ManagementRole::PlatformAdmin)
        || principal.has_role(ManagementRole::Auditor)
    {
        Ok(())
    } else {
        Err(LlmError::Forbidden)
    }
}

fn validate_group_name(name: &str) -> Result<String, LlmError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 100 || trimmed.chars().any(char::is_control) {
        return Err(LlmError::InvalidRequest);
    }
    Ok(trimmed.to_owned())
}

fn validate_member_query(query: GroupMemberQuery) -> Result<GroupMemberQuery, LlmError> {
    validate_page(query.page, query.page_size)?;
    let search = query
        .query
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if search.is_some_and(|value| value.len() > 200) {
        return Err(LlmError::InvalidRequest);
    }
    Ok(GroupMemberQuery {
        page: query.page,
        page_size: query.page_size,
        query: search.map(str::to_owned),
    })
}

fn validate_page(page: u64, page_size: u64) -> Result<(), LlmError> {
    if page == 0
        || !(1..=100).contains(&page_size)
        || page
            .checked_sub(1)
            .and_then(|page| page.checked_mul(page_size))
            .and_then(|offset| i64::try_from(offset).ok())
            .is_none()
    {
        return Err(LlmError::InvalidRequest);
    }
    Ok(())
}

fn validate_model_query(query: &AccountModelQuery) -> Result<(), LlmError> {
    let invalid_cursor = [&query.before_id, &query.after_id]
        .into_iter()
        .flatten()
        .any(|id| id.is_empty() || id.len() > 64);
    if query.limit == 0
        || query.limit > MAX_MODEL_LIST_LIMIT
        || (query.before_id.is_some() && query.after_id.is_some())
        || invalid_cursor
    {
        return Err(LlmError::InvalidRequest);
    }
    Ok(())
}

fn paginate_models(
    models: Vec<AccountModelView>,
    query: AccountModelQuery,
) -> Result<AccountModelPage, LlmError> {
    let limit = query.limit as usize;
    let (start, end, has_more) = match (query.before_id, query.after_id) {
        (Some(before_id), None) => {
            let end = model_position(&models, &before_id)?;
            let start = end.saturating_sub(limit);
            (start, end, start > 0)
        }
        (None, Some(after_id)) => {
            let start = model_position(&models, &after_id)? + 1;
            let end = start.saturating_add(limit).min(models.len());
            (start, end, end < models.len())
        }
        (None, None) => {
            let end = limit.min(models.len());
            (0, end, end < models.len())
        }
        (Some(_), Some(_)) => return Err(LlmError::InvalidRequest),
    };
    Ok(AccountModelPage {
        items: models[start..end].to_vec(),
        has_more,
    })
}

fn model_position(models: &[AccountModelView], id: &str) -> Result<usize, LlmError> {
    models
        .iter()
        .position(|model| model.name == id)
        .ok_or(LlmError::InvalidRequest)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, sync::Mutex};

    use async_trait::async_trait;

    use super::*;
    use crate::{
        application::llm::{
            ApiKeyPolicyView, GroupSource, UsageBreakdownDimension, UsageGranularity,
        },
        domain::pricing::ModelPricing,
    };

    fn pricing() -> ModelPricing {
        ModelPricing {
            currency: Currency::Cny,
            input: 1_000_000,
            output: 1_000_000,
            cache_creation_input: 0,
            cache_read_input: 0,
        }
    }

    struct FakeStore {
        calls: Mutex<usize>,
        models: Mutex<Vec<Uuid>>,
        member_user_ids: Mutex<Vec<Uuid>>,
        account_models: Mutex<Vec<AccountModelView>>,
        policy: Mutex<ApiKeyPolicyView>,
    }

    impl Default for FakeStore {
        fn default() -> Self {
            Self {
                calls: Mutex::new(0),
                models: Mutex::new(Vec::new()),
                member_user_ids: Mutex::new(Vec::new()),
                account_models: Mutex::new(Vec::new()),
                policy: Mutex::new(ApiKeyPolicyView {
                    tenant_enabled: false,
                    user_enabled: false,
                }),
            }
        }
    }

    fn fake_group(name: String, source: GroupSource, member_count: u64) -> GroupView {
        GroupView {
            id: Uuid::from_u128(0x5001),
            name,
            source,
            member_count,
            model_ids: Vec::new(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[async_trait]
    impl GovernanceStore for FakeStore {
        async fn account_models(
            &self,
            _: Uuid,
            _: Option<Uuid>,
        ) -> Result<Vec<AccountModelView>, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(self.account_models.lock().expect("account models").clone())
        }

        async fn api_key_policy(&self, _: Uuid) -> Result<ApiKeyPolicyView, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(*self.policy.lock().expect("API key policy"))
        }

        async fn tenant_api_keys_enabled(&self, _: Option<Uuid>) -> Result<bool, LlmError> {
            Ok(false)
        }

        async fn set_tenant_api_keys_enabled(
            &self,
            _: Uuid,
            _: Option<Uuid>,
            _: bool,
            _: String,
        ) -> Result<(), LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(())
        }

        async fn set_user_api_keys_enabled(
            &self,
            _: Uuid,
            _: Uuid,
            _: bool,
            _: String,
        ) -> Result<(), LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(())
        }

        async fn list_groups(&self, _: Option<Uuid>) -> Result<Vec<GroupView>, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(Vec::new())
        }

        async fn create_group(
            &self,
            _: Uuid,
            _: Option<Uuid>,
            name: String,
            _: String,
        ) -> Result<GroupView, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(fake_group(name, GroupSource::Local, 0))
        }

        async fn update_group(
            &self,
            _: Uuid,
            _: Uuid,
            name: String,
            _: String,
        ) -> Result<GroupView, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(fake_group(name, GroupSource::Local, 0))
        }

        async fn delete_group(&self, _: Uuid, _: Uuid, _: String) -> Result<(), LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(())
        }

        async fn group_members(
            &self,
            _: Uuid,
            query: GroupMemberQuery,
        ) -> Result<GroupMemberPage, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(GroupMemberPage {
                items: Vec::new(),
                page: query.page,
                page_size: query.page_size,
                total: 0,
            })
        }

        async fn replace_group_members(
            &self,
            _: Uuid,
            _: Uuid,
            user_ids: Vec<Uuid>,
            _: String,
        ) -> Result<GroupView, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            *self.member_user_ids.lock().expect("member user ids") = user_ids.clone();
            Ok(fake_group(
                "local".to_owned(),
                GroupSource::Local,
                user_ids.len() as u64,
            ))
        }

        async fn replace_group_models(
            &self,
            _: Uuid,
            _: Uuid,
            model_ids: Vec<Uuid>,
            _: String,
        ) -> Result<GroupView, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            *self.models.lock().expect("models") = model_ids;
            Err(LlmError::NotFound)
        }

        async fn quota(&self, _: Uuid) -> Result<Vec<BalanceView>, LlmError> {
            Ok(vec![BalanceView {
                currency: Currency::Cny,
                balance: 10,
                reserved: 2,
            }])
        }

        async fn adjust_quota(&self, _: QuotaAdjustment) -> Result<Vec<BalanceView>, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(vec![BalanceView {
                currency: Currency::Cny,
                balance: 10,
                reserved: 0,
            }])
        }

        async fn usage(&self, query: UsageListQuery) -> Result<UsagePage, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(UsagePage {
                items: Vec::new(),
                page: query.page,
                page_size: query.page_size,
                total: 0,
            })
        }

        async fn usage_summary(&self, _: UsageSummaryQuery) -> Result<UsageSummary, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Err(LlmError::NotFound)
        }

        async fn usage_breakdown(
            &self,
            _: UsageBreakdownQuery,
        ) -> Result<UsageBreakdownPage, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Err(LlmError::NotFound)
        }
    }

    fn principal(role: ManagementRole) -> Principal {
        Principal {
            user_id: Uuid::new_v4(),
            subject: "governance-test".to_owned(),
            tenant: "default".to_owned(),
            roles: BTreeSet::from([role]),
        }
    }

    #[tokio::test]
    async fn account_models_are_sorted_and_own_policy_uses_tenant_or_user() {
        let store = std::sync::Arc::new(FakeStore::default());
        *store.account_models.lock().expect("account models") = vec![
            AccountModelView {
                id: Uuid::from_u128(2),
                name: "zeta".to_owned(),
                display_name: None,
                created_at: OffsetDateTime::UNIX_EPOCH,
                max_context_tokens: 64_000,
                max_request_bytes: 1_048_576,
                pricing: pricing(),
            },
            AccountModelView {
                id: Uuid::from_u128(1),
                name: "alpha".to_owned(),
                display_name: None,
                created_at: OffsetDateTime::UNIX_EPOCH,
                max_context_tokens: 32_000,
                max_request_bytes: 262_144,
                pricing: pricing(),
            },
        ];
        let service = GovernanceService::new(store.clone());
        let models = service
            .own_models(Uuid::new_v4())
            .await
            .expect("account models");
        assert_eq!(
            models
                .iter()
                .map(|model| model.name.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "zeta"]
        );

        for (tenant_enabled, user_enabled, expected) in [
            (false, false, false),
            (true, false, true),
            (false, true, true),
            (true, true, true),
        ] {
            *store.policy.lock().expect("API key policy") = ApiKeyPolicyView {
                tenant_enabled,
                user_enabled,
            };
            assert_eq!(
                service
                    .own_api_key_policy(Uuid::new_v4())
                    .await
                    .expect("own API key policy"),
                expected
            );
        }
    }

    #[tokio::test]
    async fn admin_policy_returns_raw_user_flag_and_requires_platform_admin() {
        let store = std::sync::Arc::new(FakeStore::default());
        *store.policy.lock().expect("API key policy") = ApiKeyPolicyView {
            tenant_enabled: true,
            user_enabled: false,
        };
        let service = GovernanceService::new(store.clone());
        let target = Uuid::new_v4();
        assert!(
            !service
                .admin_user_api_key_policy(&principal(ManagementRole::PlatformAdmin), target)
                .await
                .expect("raw user policy")
        );
        let calls = *store.calls.lock().expect("calls");
        assert_eq!(
            service
                .admin_user_api_key_policy(&principal(ManagementRole::Viewer), target)
                .await
                .err(),
            Some(LlmError::Forbidden)
        );
        assert_eq!(*store.calls.lock().expect("calls"), calls);
    }

    #[tokio::test]
    async fn governance_mutations_fail_closed_before_storage_without_platform_admin() {
        let store = std::sync::Arc::new(FakeStore::default());
        let service = GovernanceService::new(store.clone());
        let viewer = principal(ManagementRole::Viewer);
        assert_eq!(
            service
                .set_tenant_api_keys_enabled(&viewer, true, "req".to_owned())
                .await
                .err(),
            Some(LlmError::Forbidden)
        );
        assert_eq!(
            service.list_groups(&viewer, None).await.err(),
            Some(LlmError::Forbidden)
        );
        assert_eq!(
            service
                .adjust_quota(
                    &viewer,
                    Uuid::new_v4(),
                    Uuid::new_v4(),
                    Currency::Cny,
                    10,
                    "req".to_owned(),
                )
                .await
                .err(),
            Some(LlmError::Forbidden)
        );
        assert_eq!(*store.calls.lock().expect("calls"), 0);
    }

    #[tokio::test]
    async fn auditor_can_read_but_cannot_mutate_governance() {
        let store = std::sync::Arc::new(FakeStore::default());
        let service = GovernanceService::new(store.clone());
        let auditor = principal(ManagementRole::Auditor);
        assert_eq!(
            service
                .admin_quota(&auditor, Uuid::new_v4())
                .await
                .expect("auditor reads quota")
                .first()
                .expect("one currency account")
                .balance,
            10
        );
        assert_eq!(
            service.list_groups(&auditor, None).await.err(),
            Some(LlmError::Forbidden)
        );
        assert_eq!(*store.calls.lock().expect("calls"), 0);
    }

    #[tokio::test]
    async fn group_grants_are_sorted_deduplicated_and_pagination_is_bounded() {
        let store = std::sync::Arc::new(FakeStore::default());
        let service = GovernanceService::new(store.clone());
        let admin = principal(ManagementRole::PlatformAdmin);
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let _ = service
            .replace_group_models(
                &admin,
                Uuid::new_v4(),
                vec![second, first, second],
                "req".to_owned(),
            )
            .await;
        assert_eq!(*store.calls.lock().expect("calls"), 1);
        let mut expected = vec![second, first, second];
        expected.sort_unstable();
        expected.dedup();
        assert_eq!(*store.models.lock().expect("models"), expected);
        assert_eq!(
            service
                .own_usage(Uuid::new_v4(), UsageListFilter::default(), 0, 20)
                .await
                .err(),
            Some(LlmError::InvalidRequest)
        );
        assert_eq!(
            service
                .own_usage(Uuid::new_v4(), UsageListFilter::default(), 1, 101)
                .await
                .err(),
            Some(LlmError::InvalidRequest)
        );
        assert_eq!(
            service
                .own_usage(
                    Uuid::new_v4(),
                    UsageListFilter {
                        from: Some(OffsetDateTime::UNIX_EPOCH),
                        to: None,
                        ..UsageListFilter::default()
                    },
                    1,
                    20,
                )
                .await
                .err(),
            Some(LlmError::InvalidRequest)
        );
        assert_eq!(*store.calls.lock().expect("calls"), 1);
    }

    #[tokio::test]
    async fn usage_analytics_requires_a_reader_and_a_validated_query() {
        let store = std::sync::Arc::new(FakeStore::default());
        let service = GovernanceService::new(store.clone());
        let viewer = principal(ManagementRole::Viewer);
        let auditor = principal(ManagementRole::Auditor);
        let from = OffsetDateTime::parse(
            "2026-12-01T00:00:00+08:00",
            &time::format_description::well_known::Rfc3339,
        )
        .expect("aligned test range start");
        let range = UsageRange::new(from, from + time::Duration::days(7), UsageGranularity::Day)
            .expect("aligned range");
        let breakdown = |order, currency| UsageBreakdownQuery {
            range,
            scope: UsageScope::default(),
            dimension: UsageBreakdownDimension::User,
            order,
            currency,
            page: 1,
            page_size: 20,
        };

        assert_eq!(
            service
                .admin_usage_summary(&viewer, range, UsageScope::default())
                .await
                .err(),
            Some(LlmError::Forbidden)
        );
        assert_eq!(
            service
                .admin_usage_breakdown(&viewer, breakdown(UsageBreakdownOrder::Tokens, None))
                .await
                .err(),
            Some(LlmError::Forbidden)
        );
        assert_eq!(*store.calls.lock().expect("calls"), 0);

        // The fake store has no analytics data, so a reader reaches the store.
        assert_eq!(
            service
                .admin_usage_summary(&auditor, range, UsageScope::default())
                .await
                .err(),
            Some(LlmError::NotFound)
        );
        assert_eq!(
            service
                .admin_usage_breakdown(&auditor, breakdown(UsageBreakdownOrder::Charged, None))
                .await
                .err(),
            Some(LlmError::InvalidRequest)
        );
        assert_eq!(
            service
                .admin_usage_breakdown(
                    &auditor,
                    breakdown(UsageBreakdownOrder::Charged, Some(Currency::Cny))
                )
                .await
                .err(),
            Some(LlmError::NotFound)
        );
        assert_eq!(
            service
                .admin_usage_summary(
                    &auditor,
                    range,
                    UsageScope {
                        user_id: Some(Uuid::nil()),
                        logical_model_id: None,
                        tenant_id: None,
                    },
                )
                .await
                .err(),
            Some(LlmError::InvalidRequest)
        );
        // Only the two reader queries that passed validation reached the store.
        assert_eq!(*store.calls.lock().expect("calls"), 2);
    }

    #[tokio::test]
    async fn data_plane_model_pages_use_logical_names_as_cursors() {
        let store = std::sync::Arc::new(FakeStore::default());
        *store.account_models.lock().expect("account models") = ["charlie", "alpha", "bravo"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| AccountModelView {
                id: Uuid::from_u128(index as u128 + 1),
                name: name.to_owned(),
                display_name: None,
                created_at: OffsetDateTime::UNIX_EPOCH,
                max_context_tokens: 32_000,
                max_request_bytes: 262_144,
                pricing: pricing(),
            })
            .collect();
        let service = GovernanceService::new(store);
        let user_id = Uuid::new_v4();

        let first = service
            .own_model_page(
                user_id,
                AccountModelQuery {
                    limit: 2,
                    before_id: None,
                    after_id: None,
                },
                None,
            )
            .await
            .expect("first model page");
        assert_eq!(
            first
                .items
                .iter()
                .map(|model| model.name.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "bravo"]
        );
        assert!(first.has_more);

        let next = service
            .own_model_page(
                user_id,
                AccountModelQuery {
                    limit: 2,
                    before_id: None,
                    after_id: Some("bravo".to_owned()),
                },
                None,
            )
            .await
            .expect("next model page");
        assert_eq!(next.items[0].name, "charlie");
        assert!(!next.has_more);

        let previous = service
            .own_model_page(
                user_id,
                AccountModelQuery {
                    limit: 1,
                    before_id: Some("charlie".to_owned()),
                    after_id: None,
                },
                None,
            )
            .await
            .expect("previous model page");
        assert_eq!(previous.items[0].name, "bravo");
        assert!(previous.has_more);

        for query in [
            AccountModelQuery {
                limit: 0,
                before_id: None,
                after_id: None,
            },
            AccountModelQuery {
                limit: 1001,
                before_id: None,
                after_id: None,
            },
            AccountModelQuery {
                limit: 20,
                before_id: Some("alpha".to_owned()),
                after_id: Some("bravo".to_owned()),
            },
            AccountModelQuery {
                limit: 20,
                before_id: None,
                after_id: Some("not-authorized".to_owned()),
            },
        ] {
            assert_eq!(
                service.own_model_page(user_id, query, None).await.err(),
                Some(LlmError::InvalidRequest)
            );
        }
    }

    #[tokio::test]
    async fn group_management_requires_platform_admin_before_store_access() {
        let store = std::sync::Arc::new(FakeStore::default());
        let service = GovernanceService::new(store.clone());
        let group_id = Uuid::new_v4();
        let query = GroupMemberQuery {
            page: 1,
            page_size: 20,
            query: None,
        };
        for role in [ManagementRole::Viewer, ManagementRole::Auditor] {
            let principal = principal(role);
            assert_eq!(
                service
                    .create_group(&principal, "研发一组", None, "req".to_owned())
                    .await
                    .err(),
                Some(LlmError::Forbidden)
            );
            assert_eq!(
                service
                    .update_group(&principal, group_id, "新名称", "req".to_owned())
                    .await
                    .err(),
                Some(LlmError::Forbidden)
            );
            assert_eq!(
                service
                    .delete_group(&principal, group_id, "req".to_owned())
                    .await
                    .err(),
                Some(LlmError::Forbidden)
            );
            assert_eq!(
                service
                    .group_members(&principal, group_id, query.clone())
                    .await
                    .err(),
                Some(LlmError::Forbidden)
            );
            assert_eq!(
                service
                    .replace_group_members(
                        &principal,
                        group_id,
                        vec![Uuid::new_v4()],
                        "req".to_owned(),
                    )
                    .await
                    .err(),
                Some(LlmError::Forbidden)
            );
        }
        assert_eq!(*store.calls.lock().expect("calls"), 0);
    }

    #[tokio::test]
    async fn local_group_name_and_member_inputs_are_validated_and_normalized() {
        let store = std::sync::Arc::new(FakeStore::default());
        let service = GovernanceService::new(store.clone());
        let admin = principal(ManagementRole::PlatformAdmin);
        let group_id = Uuid::new_v4();

        for invalid in [
            "",
            "   ",
            "bad\nname",
            "bad\tname",
            "bad\rname",
            "bad\u{0000}name",
            &"a".repeat(101),
            &"研".repeat(34), // 102 UTF-8 bytes exceeds the 100-byte limit.
        ] {
            assert_eq!(
                service
                    .create_group(&admin, invalid, None, "req".to_owned())
                    .await
                    .err(),
                Some(LlmError::InvalidRequest),
                "name: {invalid:?}"
            );
            assert_eq!(
                service
                    .update_group(&admin, group_id, invalid, "req".to_owned())
                    .await
                    .err(),
                Some(LlmError::InvalidRequest),
                "rename: {invalid:?}"
            );
        }
        assert_eq!(*store.calls.lock().expect("calls"), 0);

        let hundred_bytes = "研".repeat(33) + "a"; // 100 UTF-8 bytes.
        assert_eq!(hundred_bytes.len(), 100);
        let created = service
            .create_group(
                &admin,
                &format!("  {hundred_bytes}  "),
                None,
                "req".to_owned(),
            )
            .await
            .expect("valid trimmed name within 100 bytes");
        assert_eq!(created.name, hundred_bytes);
        assert_eq!(created.source, GroupSource::Local);

        for query in [
            GroupMemberQuery {
                page: 0,
                page_size: 20,
                query: None,
            },
            GroupMemberQuery {
                page: 1,
                page_size: 0,
                query: None,
            },
            GroupMemberQuery {
                page: 1,
                page_size: 101,
                query: None,
            },
            GroupMemberQuery {
                page: u64::MAX,
                page_size: 100,
                query: None,
            },
            GroupMemberQuery {
                page: 1,
                page_size: 20,
                query: Some("x".repeat(201)),
            },
        ] {
            assert_eq!(
                service.group_members(&admin, group_id, query).await.err(),
                Some(LlmError::InvalidRequest)
            );
        }
        assert_eq!(*store.calls.lock().expect("calls"), 1);

        let first = Uuid::from_u128(10);
        let second = Uuid::from_u128(20);
        let updated = service
            .replace_group_members(
                &admin,
                group_id,
                vec![second, first, second],
                "req".to_owned(),
            )
            .await
            .expect("deduplicated member replacement");
        assert_eq!(updated.member_count, 2);
        let mut expected = vec![first, second];
        expected.sort_unstable();
        assert_eq!(
            *store.member_user_ids.lock().expect("member user ids"),
            expected
        );

        let calls = *store.calls.lock().expect("calls");
        assert_eq!(
            service
                .replace_group_members(&admin, group_id, vec![Uuid::nil()], "req".to_owned())
                .await
                .err(),
            Some(LlmError::InvalidRequest)
        );
        let over_limit = (1..=1001).map(Uuid::from_u128).collect();
        assert_eq!(
            service
                .replace_group_members(&admin, group_id, over_limit, "req".to_owned())
                .await
                .err(),
            Some(LlmError::InvalidRequest)
        );
        assert_eq!(*store.calls.lock().expect("calls"), calls);
    }
}
