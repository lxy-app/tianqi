use std::sync::Arc;

use uuid::Uuid;

use super::{AuditPage, AuditQuery, DirectoryStore, IdentityApplicationError, UserPage, UserQuery};
use crate::domain::identity::{ManagementRole, Principal, User, UserUpdate, ensure_update_allowed};

#[derive(Clone)]
pub(crate) struct DirectoryService {
    store: Arc<dyn DirectoryStore>,
}

impl DirectoryService {
    pub(crate) const fn new(store: Arc<dyn DirectoryStore>) -> Self {
        Self { store }
    }

    pub(crate) async fn list_users(
        &self,
        principal: &Principal,
        query: UserQuery,
    ) -> Result<UserPage, IdentityApplicationError> {
        require_platform_administrator(principal)?;
        validate_page(query.page, query.page_size)?;
        self.store.list_users(query).await
    }

    pub(crate) async fn user_detail(
        &self,
        principal: &Principal,
        user_id: Uuid,
    ) -> Result<(User, Vec<super::AuditEvent>), IdentityApplicationError> {
        require_platform_administrator(principal)?;
        self.store
            .user_detail(user_id)
            .await?
            .ok_or(IdentityApplicationError::UserNotFound)
    }

    pub(crate) async fn update_user(
        &self,
        principal: &Principal,
        user_id: Uuid,
        update: UserUpdate,
        request_id: String,
    ) -> Result<User, IdentityApplicationError> {
        if !principal.has_role(ManagementRole::PlatformAdmin) {
            self.store
                .record_update_failure(principal.user_id, user_id, update, request_id, "forbidden")
                .await?;
            return Err(IdentityApplicationError::Forbidden);
        }
        let mut transaction = self.store.begin_user_update(user_id).await?;
        let Some(user) = transaction.target_user().await? else {
            drop(transaction);
            self.store
                .record_update_failure(
                    principal.user_id,
                    user_id,
                    update,
                    request_id,
                    "user_not_found",
                )
                .await?;
            return Err(IdentityApplicationError::UserNotFound);
        };
        let administrator_count = transaction.active_platform_admin_count().await?;
        if let Err(error) = ensure_update_allowed(&user, administrator_count, &update) {
            drop(transaction);
            self.store
                .record_update_failure(
                    principal.user_id,
                    user_id,
                    update,
                    request_id,
                    "last_platform_admin",
                )
                .await?;
            return Err(error.into());
        }
        let updated = transaction
            .apply(principal.user_id, user_id, update, request_id)
            .await?;
        transaction.commit().await?;
        Ok(updated)
    }

    pub(crate) async fn list_audit_events(
        &self,
        principal: &Principal,
        query: AuditQuery,
    ) -> Result<AuditPage, IdentityApplicationError> {
        if !principal.has_role(ManagementRole::PlatformAdmin)
            && !principal.has_role(ManagementRole::Auditor)
        {
            return Err(IdentityApplicationError::Forbidden);
        }
        validate_page(query.page, query.page_size)?;
        if query.from.zip(query.to).is_some_and(|(from, to)| from > to) {
            return Err(IdentityApplicationError::InvalidQuery);
        }
        self.store.list_audit_events(query).await
    }
}

fn require_platform_administrator(principal: &Principal) -> Result<(), IdentityApplicationError> {
    if principal.has_role(ManagementRole::PlatformAdmin) {
        Ok(())
    } else {
        Err(IdentityApplicationError::Forbidden)
    }
}

fn validate_page(page: u64, page_size: u64) -> Result<(), IdentityApplicationError> {
    if page == 0 || !(1..=100).contains(&page_size) {
        return Err(IdentityApplicationError::InvalidQuery);
    }
    page.checked_sub(1)
        .and_then(|page| page.checked_mul(page_size))
        .and_then(|offset| i64::try_from(offset).ok())
        .ok_or(IdentityApplicationError::InvalidQuery)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extreme_page_offsets_are_rejected_as_client_errors() {
        assert_eq!(
            validate_page(u64::MAX, 100),
            Err(IdentityApplicationError::InvalidQuery)
        );
        assert_eq!(validate_page(1, 100), Ok(()));
    }
}
