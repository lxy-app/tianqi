use std::collections::BTreeSet;

use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UserStatus {
    Active,
    Disabled,
}

impl UserStatus {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ManagementRole {
    PlatformAdmin,
    Auditor,
    Viewer,
}

impl ManagementRole {
    pub(crate) const ALL: [Self; 3] = [Self::PlatformAdmin, Self::Auditor, Self::Viewer];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::PlatformAdmin => "platform_admin",
            Self::Auditor => "auditor",
            Self::Viewer => "viewer",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.as_str() == value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct User {
    pub(crate) id: Uuid,
    pub(crate) issuer: String,
    pub(crate) subject: String,
    pub(crate) email: Option<String>,
    pub(crate) display_name: String,
    pub(crate) source: String,
    pub(crate) tenant: String,
    pub(crate) status: UserStatus,
    pub(crate) roles: BTreeSet<ManagementRole>,
    pub(crate) group_ids: Vec<Uuid>,
    pub(crate) groups: Vec<String>,
    pub(crate) last_login_at: Option<OffsetDateTime>,
    pub(crate) session_count: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Principal {
    pub(crate) user_id: Uuid,
    pub(crate) subject: String,
    pub(crate) tenant: String,
    pub(crate) roles: BTreeSet<ManagementRole>,
}

impl Principal {
    pub(crate) fn has_management_access(&self) -> bool {
        !self.roles.is_empty()
    }

    pub(crate) fn has_role(&self, role: ManagementRole) -> bool {
        self.roles.contains(&role)
    }
}

impl From<&User> for Principal {
    fn from(user: &User) -> Self {
        Self {
            user_id: user.id,
            subject: user.subject.clone(),
            tenant: user.tenant.clone(),
            roles: user.roles.clone(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum UserUpdate {
    SetStatus(UserStatus),
    SetRoles(BTreeSet<ManagementRole>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum IdentityError {
    #[error("the last active platform administrator cannot be disabled or demoted")]
    LastPlatformAdministrator,
}

pub(crate) fn ensure_update_allowed(
    user: &User,
    active_platform_administrators: u64,
    update: &UserUpdate,
) -> Result<(), IdentityError> {
    let target_is_active_administrator =
        user.status == UserStatus::Active && user.roles.contains(&ManagementRole::PlatformAdmin);
    let removes_active_administrator = match update {
        UserUpdate::SetStatus(UserStatus::Disabled) => target_is_active_administrator,
        UserUpdate::SetStatus(UserStatus::Active) => false,
        UserUpdate::SetRoles(roles) => {
            target_is_active_administrator && !roles.contains(&ManagementRole::PlatformAdmin)
        }
    };

    if removes_active_administrator && active_platform_administrators <= 1 {
        return Err(IdentityError::LastPlatformAdministrator);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn administrator() -> User {
        User {
            id: Uuid::new_v4(),
            issuer: "https://dex.example.test".to_owned(),
            subject: "admin".to_owned(),
            email: None,
            display_name: "Admin".to_owned(),
            source: "dex".to_owned(),
            tenant: "default".to_owned(),
            status: UserStatus::Active,
            roles: BTreeSet::from([ManagementRole::PlatformAdmin]),
            group_ids: Vec::new(),
            groups: Vec::new(),
            last_login_at: None,
            session_count: 1,
        }
    }

    #[test]
    fn last_active_platform_administrator_cannot_be_disabled() {
        let error = ensure_update_allowed(
            &administrator(),
            1,
            &UserUpdate::SetStatus(UserStatus::Disabled),
        )
        .expect_err("last administrator must be protected");

        assert_eq!(error, IdentityError::LastPlatformAdministrator);
    }

    #[test]
    fn last_active_platform_administrator_cannot_be_demoted() {
        let error = ensure_update_allowed(
            &administrator(),
            1,
            &UserUpdate::SetRoles(BTreeSet::from([ManagementRole::Viewer])),
        )
        .expect_err("last administrator must be protected");

        assert_eq!(error, IdentityError::LastPlatformAdministrator);
    }

    #[test]
    fn administrator_can_be_demoted_when_another_active_administrator_exists() {
        ensure_update_allowed(&administrator(), 2, &UserUpdate::SetRoles(BTreeSet::new()))
            .expect("another administrator preserves the invariant");
    }

    #[test]
    fn disabling_a_non_administrator_does_not_depend_on_administrator_count() {
        let mut user = administrator();
        user.roles = BTreeSet::from([ManagementRole::Viewer]);

        ensure_update_allowed(&user, 1, &UserUpdate::SetStatus(UserStatus::Disabled))
            .expect("viewer can be disabled");
    }

    #[test]
    fn disabled_administrator_does_not_count_as_the_last_active_administrator() {
        let mut user = administrator();
        user.status = UserStatus::Disabled;

        ensure_update_allowed(&user, 0, &UserUpdate::SetRoles(BTreeSet::new()))
            .expect("inactive administrator can be changed");
    }
}
