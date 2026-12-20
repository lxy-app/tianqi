use std::collections::BTreeSet;

use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum McpAction {
    ServiceUse,
    ToolDiscover,
    ToolInvoke,
}

impl McpAction {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::ServiceUse => "service.use",
            Self::ToolDiscover => "tool.discover",
            Self::ToolInvoke => "tool.invoke",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "service.use" => Some(Self::ServiceUse),
            "tool.discover" => Some(Self::ToolDiscover),
            "tool.invoke" => Some(Self::ToolInvoke),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum McpPolicyEffect {
    Allow,
    Deny,
}

impl McpPolicyEffect {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "allow" => Some(Self::Allow),
            "deny" => Some(Self::Deny),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct McpPolicyRule {
    pub(crate) group_id: Uuid,
    pub(crate) service_id: Uuid,
    pub(crate) tool_version_id: Option<Uuid>,
    pub(crate) action: McpAction,
    pub(crate) effect: McpPolicyEffect,
}

impl McpPolicyRule {
    pub(crate) fn validate(&self) -> Result<(), McpPolicyError> {
        if self.group_id.is_nil() || self.service_id.is_nil() {
            return Err(McpPolicyError::InvalidRule);
        }
        match (self.action, self.tool_version_id) {
            (McpAction::ServiceUse, None) => {}
            (McpAction::ToolDiscover | McpAction::ToolInvoke, Some(id)) if !id.is_nil() => {}
            _ => return Err(McpPolicyError::InvalidRule),
        }
        Ok(())
    }

    fn tuple(&self) -> (Uuid, McpAction, Uuid, Option<Uuid>) {
        (
            self.group_id,
            self.action,
            self.service_id,
            self.tool_version_id,
        )
    }

    fn applies(&self, service_id: Uuid, action: McpAction, tool_version_id: Option<Uuid>) -> bool {
        self.service_id == service_id
            && self.action == action
            && self.tool_version_id == tool_version_id
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum McpPolicyError {
    #[error("the MCP policy rule is invalid")]
    InvalidRule,
    #[error("the MCP policy contains the same authorization tuple twice")]
    DuplicateRule,
    #[error("the MCP policy release is invalid")]
    InvalidRelease,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct McpPolicyRelease {
    pub(crate) id: Uuid,
    pub(crate) version: u64,
    pub(crate) rules: Vec<McpPolicyRule>,
}

impl McpPolicyRelease {
    pub(crate) fn validate(&self) -> Result<(), McpPolicyError> {
        if self.id.is_nil() || self.version == 0 {
            return Err(McpPolicyError::InvalidRelease);
        }
        validate_policy_rules(&self.rules)
    }

    pub(crate) fn authorize(
        &self,
        user_group_ids: &[Uuid],
        service_id: Uuid,
        action: McpAction,
        tool_version_id: Option<Uuid>,
    ) -> bool {
        let mut allowed = false;
        for rule in &self.rules {
            if !user_group_ids.contains(&rule.group_id)
                || !rule.applies(service_id, action, tool_version_id)
            {
                continue;
            }
            match rule.effect {
                McpPolicyEffect::Deny => return false,
                McpPolicyEffect::Allow => allowed = true,
            }
        }
        allowed
    }
}

pub(crate) fn validate_policy_rules(rules: &[McpPolicyRule]) -> Result<(), McpPolicyError> {
    let mut tuples = BTreeSet::new();
    for rule in rules {
        rule.validate()?;
        if !tuples.insert(rule.tuple()) {
            return Err(McpPolicyError::DuplicateRule);
        }
    }
    Ok(())
}

/// Default-deny authorization over the current complete policy release.
pub(crate) fn authorize(
    policy: Option<&McpPolicyRelease>,
    user_group_ids: &[Uuid],
    service_id: Uuid,
    action: McpAction,
    tool_version_id: Option<Uuid>,
) -> bool {
    policy
        .is_some_and(|policy| policy.authorize(user_group_ids, service_id, action, tool_version_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uuid(value: u128) -> Uuid {
        Uuid::from_u128(value)
    }

    fn rule(
        group_id: Uuid,
        action: McpAction,
        tool_version_id: Option<Uuid>,
        effect: McpPolicyEffect,
    ) -> McpPolicyRule {
        McpPolicyRule {
            group_id,
            service_id: uuid(10),
            tool_version_id,
            action,
            effect,
        }
    }

    #[test]
    fn no_policy_or_no_matching_allow_is_denied() {
        assert!(!authorize(
            None,
            &[uuid(1)],
            uuid(10),
            McpAction::ServiceUse,
            None
        ));
        let release = McpPolicyRelease {
            id: uuid(2),
            version: 1,
            rules: vec![rule(
                uuid(1),
                McpAction::ToolInvoke,
                Some(uuid(20)),
                McpPolicyEffect::Allow,
            )],
        };
        assert!(!authorize(
            Some(&release),
            &[uuid(1)],
            uuid(10),
            McpAction::ServiceUse,
            None
        ));
    }

    #[test]
    fn explicit_deny_wins_over_an_allow_from_another_group() {
        let release = McpPolicyRelease {
            id: uuid(2),
            version: 1,
            rules: vec![
                rule(
                    uuid(1),
                    McpAction::ToolInvoke,
                    Some(uuid(20)),
                    McpPolicyEffect::Allow,
                ),
                rule(
                    uuid(2),
                    McpAction::ToolInvoke,
                    Some(uuid(20)),
                    McpPolicyEffect::Deny,
                ),
            ],
        };
        assert!(!release.authorize(
            &[uuid(1), uuid(2)],
            uuid(10),
            McpAction::ToolInvoke,
            Some(uuid(20))
        ));
    }

    #[test]
    fn tool_version_bound_grants_do_not_inherit_to_new_versions() {
        let release = McpPolicyRelease {
            id: uuid(2),
            version: 1,
            rules: vec![rule(
                uuid(1),
                McpAction::ToolInvoke,
                Some(uuid(20)),
                McpPolicyEffect::Allow,
            )],
        };
        assert!(release.authorize(&[uuid(1)], uuid(10), McpAction::ToolInvoke, Some(uuid(20))));
        assert!(!release.authorize(&[uuid(1)], uuid(10), McpAction::ToolInvoke, Some(uuid(21))));
    }

    #[test]
    fn duplicate_authorization_tuples_are_rejected() {
        let release = McpPolicyRelease {
            id: uuid(2),
            version: 1,
            rules: vec![
                rule(uuid(1), McpAction::ServiceUse, None, McpPolicyEffect::Allow),
                rule(uuid(1), McpAction::ServiceUse, None, McpPolicyEffect::Deny),
            ],
        };
        assert_eq!(release.validate(), Err(McpPolicyError::DuplicateRule));
    }
}
