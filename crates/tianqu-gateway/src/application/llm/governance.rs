use std::sync::Arc;

use time::OffsetDateTime;
use uuid::Uuid;

use super::{GovernanceStore, GroupView, LlmError, QuotaAdjustment, QuotaView, UsagePage};
use crate::domain::identity::{ManagementRole, Principal};

#[derive(Clone)]
pub(crate) struct GovernanceService {
    store: Arc<dyn GovernanceStore>,
}

impl GovernanceService {
    pub(crate) const fn new(store: Arc<dyn GovernanceStore>) -> Self {
        Self { store }
    }

    pub(crate) async fn tenant_api_keys_enabled(&self) -> Result<bool, LlmError> {
        self.store.tenant_api_keys_enabled().await
    }

    pub(crate) async fn set_tenant_api_keys_enabled(
        &self,
        principal: &Principal,
        enabled: bool,
        request_id: String,
    ) -> Result<(), LlmError> {
        require_admin(principal)?;
        self.store
            .set_tenant_api_keys_enabled(principal.user_id, enabled, request_id)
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
    ) -> Result<Vec<GroupView>, LlmError> {
        require_admin(principal)?;
        self.store.list_groups().await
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

    pub(crate) async fn own_quota(&self, user_id: Uuid) -> Result<QuotaView, LlmError> {
        self.store.quota(user_id).await
    }

    pub(crate) async fn admin_quota(
        &self,
        principal: &Principal,
        target_user_id: Uuid,
    ) -> Result<QuotaView, LlmError> {
        require_reader(principal)?;
        self.store.quota(target_user_id).await
    }

    pub(crate) async fn adjust_quota(
        &self,
        principal: &Principal,
        target_user_id: Uuid,
        operation_id: Uuid,
        delta: i64,
        request_id: String,
    ) -> Result<QuotaView, LlmError> {
        require_admin(principal)?;
        if operation_id.is_nil() || delta == 0 {
            return Err(LlmError::InvalidRequest);
        }
        self.store
            .adjust_quota(QuotaAdjustment {
                actor_user_id: principal.user_id,
                target_user_id,
                operation_id,
                delta,
                request_id,
                created_at: OffsetDateTime::now_utc(),
            })
            .await
    }

    pub(crate) async fn own_usage(
        &self,
        user_id: Uuid,
        page: u64,
        page_size: u64,
    ) -> Result<UsagePage, LlmError> {
        validate_page(page, page_size)?;
        self.store.usage(user_id, page, page_size).await
    }

    pub(crate) async fn admin_usage(
        &self,
        principal: &Principal,
        target_user_id: Uuid,
        page: u64,
        page_size: u64,
    ) -> Result<UsagePage, LlmError> {
        require_reader(principal)?;
        self.own_usage(target_user_id, page, page_size).await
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

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, sync::Mutex};

    use async_trait::async_trait;

    use super::*;

    #[derive(Default)]
    struct FakeStore {
        calls: Mutex<usize>,
        models: Mutex<Vec<Uuid>>,
    }

    #[async_trait]
    impl GovernanceStore for FakeStore {
        async fn tenant_api_keys_enabled(&self) -> Result<bool, LlmError> {
            Ok(false)
        }

        async fn set_tenant_api_keys_enabled(
            &self,
            _: Uuid,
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

        async fn list_groups(&self) -> Result<Vec<GroupView>, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(Vec::new())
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

        async fn quota(&self, _: Uuid) -> Result<QuotaView, LlmError> {
            Ok(QuotaView {
                balance: 10,
                reserved: 2,
            })
        }

        async fn adjust_quota(&self, _: QuotaAdjustment) -> Result<QuotaView, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(QuotaView {
                balance: 10,
                reserved: 0,
            })
        }

        async fn usage(&self, _: Uuid, _: u64, _: u64) -> Result<UsagePage, LlmError> {
            *self.calls.lock().expect("calls") += 1;
            Ok(UsagePage {
                items: Vec::new(),
                page: 1,
                page_size: 20,
                total: 0,
            })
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
            service.list_groups(&viewer).await.err(),
            Some(LlmError::Forbidden)
        );
        assert_eq!(
            service
                .adjust_quota(
                    &viewer,
                    Uuid::new_v4(),
                    Uuid::new_v4(),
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
                .balance,
            10
        );
        assert_eq!(
            service.list_groups(&auditor).await.err(),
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
            service.own_usage(Uuid::new_v4(), 0, 20).await.err(),
            Some(LlmError::InvalidRequest)
        );
        assert_eq!(
            service.own_usage(Uuid::new_v4(), 1, 101).await.err(),
            Some(LlmError::InvalidRequest)
        );
        assert_eq!(*store.calls.lock().expect("calls"), 1);
    }
}
