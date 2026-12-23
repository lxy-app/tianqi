use std::sync::Arc;

use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    McpControlStore, McpError, McpOperationInput, McpPolicyReleaseView, McpRestApiView,
    McpRestOperationView, McpServiceVersionView, McpServiceView, McpTargetError,
    McpTargetValidator, McpToolExposureInput, McpToolVersionInput, McpToolVersionView, McpToolView,
};
use crate::{
    application::asset::AssetChangeNotifier,
    domain::{
        identity::{ManagementRole, Principal},
        mcp::{
            McpHttpMethod, McpInputSchema, McpPathTemplate, McpRestBaseUrl,
            McpRestOperationDefinition, McpRiskLevel, McpToolEffect, McpToolVersionDefinition,
            validate_mcp_name,
        },
        policy::{McpPolicyRule, validate_policy_rules},
    },
};

#[derive(Clone)]
pub(crate) struct McpControlService {
    store: Arc<dyn McpControlStore>,
    target_validator: Arc<dyn McpTargetValidator>,
    notifier: Arc<dyn AssetChangeNotifier>,
}

impl McpControlService {
    pub(crate) fn new(
        store: Arc<dyn McpControlStore>,
        target_validator: Arc<dyn McpTargetValidator>,
        notifier: Arc<dyn AssetChangeNotifier>,
    ) -> Self {
        Self {
            store,
            target_validator,
            notifier,
        }
    }

    pub(crate) async fn list_rest_apis(
        &self,
        principal: &Principal,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<McpRestApiView>, McpError> {
        require_reader(principal)?;
        self.store.list_rest_apis(tenant_id).await
    }

    pub(crate) async fn create_rest_api(
        &self,
        principal: &Principal,
        name: String,
        base_url: String,
        tenant_id: Option<Uuid>,
        request_id: String,
    ) -> Result<McpRestApiView, McpError> {
        require_administrator(principal)?;
        validate_mcp_name(&name).map_err(McpError::InvalidDefinition)?;
        let base_url = McpRestBaseUrl::parse(&base_url).map_err(McpError::InvalidDefinition)?;
        self.target_validator
            .validate(&base_url)
            .await
            .map_err(|error| match error {
                McpTargetError::Rejected => McpError::TargetRejected,
                McpTargetError::Unavailable => McpError::TargetUnavailable,
            })?;
        let view = self
            .store
            .create_rest_api(
                principal.user_id,
                request_id,
                name,
                base_url,
                tenant_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn disable_rest_api(
        &self,
        principal: &Principal,
        rest_api_id: Uuid,
        request_id: String,
    ) -> Result<McpRestApiView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .disable_rest_api(
                principal.user_id,
                request_id,
                rest_api_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn enable_rest_api(
        &self,
        principal: &Principal,
        rest_api_id: Uuid,
        request_id: String,
    ) -> Result<McpRestApiView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .enable_rest_api(
                principal.user_id,
                request_id,
                rest_api_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn create_operation(
        &self,
        principal: &Principal,
        rest_api_id: Uuid,
        input: McpOperationInput,
        request_id: String,
    ) -> Result<McpRestOperationView, McpError> {
        require_administrator(principal)?;
        let method = McpHttpMethod::from_str(&input.method).ok_or(McpError::Unsupported)?;
        let definition = McpRestOperationDefinition {
            name: input.name,
            method,
            path_template: McpPathTemplate::parse(&input.path_template)
                .map_err(McpError::InvalidDefinition)?,
            query_parameters: input.query_parameters,
        };
        definition.validate().map_err(McpError::InvalidDefinition)?;
        let view = self
            .store
            .create_operation(
                principal.user_id,
                request_id,
                rest_api_id,
                definition,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn list_tools(
        &self,
        principal: &Principal,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<McpToolView>, McpError> {
        require_reader(principal)?;
        self.store.list_tools(tenant_id).await
    }

    pub(crate) async fn create_tool(
        &self,
        principal: &Principal,
        name: String,
        tenant_id: Option<Uuid>,
        request_id: String,
    ) -> Result<McpToolView, McpError> {
        require_administrator(principal)?;
        validate_mcp_name(&name).map_err(McpError::InvalidDefinition)?;
        let view = self
            .store
            .create_tool(
                principal.user_id,
                request_id,
                name,
                tenant_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn create_tool_version(
        &self,
        principal: &Principal,
        tool_id: Uuid,
        input: McpToolVersionInput,
        request_id: String,
    ) -> Result<McpToolVersionView, McpError> {
        require_administrator(principal)?;
        if input.effect != McpToolEffect::Read.as_str() {
            return Err(McpError::Unsupported);
        }
        let effect = McpToolEffect::from_str(&input.effect).ok_or(McpError::InvalidInput)?;
        let risk_level = McpRiskLevel::from_str(&input.risk_level).ok_or(McpError::InvalidInput)?;
        let input_schema =
            McpInputSchema::parse(input.input_schema).map_err(McpError::InvalidDefinition)?;
        let definition = McpToolVersionDefinition {
            description: input.description,
            input_schema,
            effect,
            risk_level,
            rest_operation_id: input.rest_operation_id,
            timeout_seconds: input.timeout_seconds,
        };
        definition.validate().map_err(McpError::InvalidDefinition)?;
        let view = self
            .store
            .create_tool_version(
                principal.user_id,
                request_id,
                tool_id,
                definition,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn publish_tool_version(
        &self,
        principal: &Principal,
        tool_id: Uuid,
        version: u32,
        request_id: String,
    ) -> Result<McpToolView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .publish_tool_version(
                principal.user_id,
                request_id,
                tool_id,
                version,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn disable_tool(
        &self,
        principal: &Principal,
        tool_id: Uuid,
        request_id: String,
    ) -> Result<McpToolView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .disable_tool(
                principal.user_id,
                request_id,
                tool_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn enable_tool(
        &self,
        principal: &Principal,
        tool_id: Uuid,
        request_id: String,
    ) -> Result<McpToolView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .enable_tool(
                principal.user_id,
                request_id,
                tool_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn list_services(
        &self,
        principal: &Principal,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<McpServiceView>, McpError> {
        require_reader(principal)?;
        self.store.list_services(tenant_id).await
    }

    pub(crate) async fn create_service(
        &self,
        principal: &Principal,
        name: String,
        tenant_id: Option<Uuid>,
        request_id: String,
    ) -> Result<McpServiceView, McpError> {
        require_administrator(principal)?;
        validate_mcp_name(&name).map_err(McpError::InvalidDefinition)?;
        let view = self
            .store
            .create_service(
                principal.user_id,
                request_id,
                name,
                tenant_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn create_service_version(
        &self,
        principal: &Principal,
        service_id: Uuid,
        exposures: Vec<McpToolExposureInput>,
        request_id: String,
    ) -> Result<McpServiceVersionView, McpError> {
        require_administrator(principal)?;
        for exposure in &exposures {
            validate_mcp_name(&exposure.public_name).map_err(McpError::InvalidDefinition)?;
        }
        let view = self
            .store
            .create_service_version(
                principal.user_id,
                request_id,
                service_id,
                exposures,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn publish_service_version(
        &self,
        principal: &Principal,
        service_id: Uuid,
        version: u32,
        request_id: String,
    ) -> Result<McpServiceView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .publish_service_version(
                principal.user_id,
                request_id,
                service_id,
                version,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn disable_service(
        &self,
        principal: &Principal,
        service_id: Uuid,
        request_id: String,
    ) -> Result<McpServiceView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .disable_service(
                principal.user_id,
                request_id,
                service_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn enable_service(
        &self,
        principal: &Principal,
        service_id: Uuid,
        request_id: String,
    ) -> Result<McpServiceView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .enable_service(
                principal.user_id,
                request_id,
                service_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn current_policy(
        &self,
        principal: &Principal,
        tenant_id: Option<Uuid>,
    ) -> Result<Option<McpPolicyReleaseView>, McpError> {
        require_reader(principal)?;
        self.store.current_policy(tenant_id).await
    }

    pub(crate) async fn publish_policy(
        &self,
        principal: &Principal,
        rules: Vec<McpPolicyRule>,
        tenant_id: Option<Uuid>,
        request_id: String,
    ) -> Result<McpPolicyReleaseView, McpError> {
        require_administrator(principal)?;
        validate_policy_rules(&rules).map_err(McpError::InvalidPolicy)?;
        let view = self
            .store
            .publish_policy(
                principal.user_id,
                request_id,
                rules,
                tenant_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    fn notify(&self) {
        if self.notifier.notify().is_err() {
            tracing::warn!("MCP change committed but local refresh notification failed");
        }
    }
}

fn require_reader(principal: &Principal) -> Result<(), McpError> {
    if principal.has_management_access() {
        Ok(())
    } else {
        Err(McpError::Forbidden)
    }
}

fn require_administrator(principal: &Principal) -> Result<(), McpError> {
    if principal.has_role(ManagementRole::PlatformAdmin) {
        Ok(())
    } else {
        Err(McpError::Forbidden)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::{BTreeMap, BTreeSet},
        sync::atomic::{AtomicUsize, Ordering},
        sync::{Arc, Mutex},
    };

    use async_trait::async_trait;

    use super::*;
    use crate::{
        application::asset::NotificationError,
        domain::policy::{McpAction, McpPolicyEffect},
    };

    const DEFAULT_KEY: Uuid = Uuid::from_u128(1);

    fn key(tenant_id: Option<Uuid>) -> Uuid {
        tenant_id.unwrap_or(DEFAULT_KEY)
    }

    fn principal(tenant: &str, roles: &[ManagementRole]) -> Principal {
        Principal {
            user_id: Uuid::new_v4(),
            subject: "subject".to_owned(),
            tenant: tenant.to_owned(),
            roles: roles.iter().copied().collect::<BTreeSet<_>>(),
        }
    }

    #[derive(Default)]
    struct StoreState {
        rest_apis: Vec<(Uuid, McpRestApiView)>,
        tools: Vec<(Uuid, McpToolView)>,
        services: Vec<(Uuid, McpServiceView)>,
        policies: BTreeMap<Uuid, McpPolicyReleaseView>,
    }

    struct FakeTenantStore {
        active_tenants: BTreeSet<Uuid>,
        state: Mutex<StoreState>,
    }

    impl FakeTenantStore {
        fn new(active_tenants: &[Uuid]) -> Self {
            Self {
                active_tenants: active_tenants.iter().copied().collect(),
                state: Mutex::new(StoreState::default()),
            }
        }

        fn ensure_creatable(&self, tenant_id: Option<Uuid>) -> Result<Uuid, McpError> {
            match tenant_id {
                None => Ok(DEFAULT_KEY),
                Some(id) if self.active_tenants.contains(&id) => Ok(id),
                Some(_) => Err(McpError::NotFound),
            }
        }
    }

    #[async_trait]
    impl McpControlStore for FakeTenantStore {
        async fn list_rest_apis(
            &self,
            tenant_id: Option<Uuid>,
        ) -> Result<Vec<McpRestApiView>, McpError> {
            let key = key(tenant_id);
            Ok(self
                .state
                .lock()
                .expect("state")
                .rest_apis
                .iter()
                .filter(|(owner, _)| *owner == key)
                .map(|(_, view)| view.clone())
                .collect())
        }

        async fn create_rest_api(
            &self,
            _: Uuid,
            _: String,
            name: String,
            base_url: McpRestBaseUrl,
            tenant_id: Option<Uuid>,
            now: OffsetDateTime,
        ) -> Result<McpRestApiView, McpError> {
            let key = self.ensure_creatable(tenant_id)?;
            let mut state = self.state.lock().expect("state");
            if state
                .rest_apis
                .iter()
                .any(|(owner, view)| *owner == key && view.name == name)
            {
                return Err(McpError::NameConflict);
            }
            let view = McpRestApiView {
                id: Uuid::new_v4(),
                name,
                base_url,
                disabled: false,
                created_at: now,
                updated_at: now,
                operations: Vec::new(),
            };
            state.rest_apis.push((key, view.clone()));
            Ok(view)
        }

        async fn disable_rest_api(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: OffsetDateTime,
        ) -> Result<McpRestApiView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn enable_rest_api(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: OffsetDateTime,
        ) -> Result<McpRestApiView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn create_operation(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: McpRestOperationDefinition,
            _: OffsetDateTime,
        ) -> Result<McpRestOperationView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn list_tools(&self, tenant_id: Option<Uuid>) -> Result<Vec<McpToolView>, McpError> {
            let key = key(tenant_id);
            Ok(self
                .state
                .lock()
                .expect("state")
                .tools
                .iter()
                .filter(|(owner, _)| *owner == key)
                .map(|(_, view)| view.clone())
                .collect())
        }

        async fn create_tool(
            &self,
            _: Uuid,
            _: String,
            name: String,
            tenant_id: Option<Uuid>,
            now: OffsetDateTime,
        ) -> Result<McpToolView, McpError> {
            let key = self.ensure_creatable(tenant_id)?;
            let mut state = self.state.lock().expect("state");
            let view = McpToolView {
                id: Uuid::new_v4(),
                name,
                disabled: false,
                created_at: now,
                updated_at: now,
                versions: Vec::new(),
            };
            state.tools.push((key, view.clone()));
            Ok(view)
        }

        async fn create_tool_version(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: McpToolVersionDefinition,
            _: OffsetDateTime,
        ) -> Result<McpToolVersionView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn publish_tool_version(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: u32,
            _: OffsetDateTime,
        ) -> Result<McpToolView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn disable_tool(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: OffsetDateTime,
        ) -> Result<McpToolView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn enable_tool(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: OffsetDateTime,
        ) -> Result<McpToolView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn list_services(
            &self,
            tenant_id: Option<Uuid>,
        ) -> Result<Vec<McpServiceView>, McpError> {
            let key = key(tenant_id);
            Ok(self
                .state
                .lock()
                .expect("state")
                .services
                .iter()
                .filter(|(owner, _)| *owner == key)
                .map(|(_, view)| view.clone())
                .collect())
        }

        async fn create_service(
            &self,
            _: Uuid,
            _: String,
            name: String,
            tenant_id: Option<Uuid>,
            now: OffsetDateTime,
        ) -> Result<McpServiceView, McpError> {
            let key = self.ensure_creatable(tenant_id)?;
            let mut state = self.state.lock().expect("state");
            let view = McpServiceView {
                id: Uuid::new_v4(),
                name,
                disabled: false,
                current_release_id: None,
                created_at: now,
                updated_at: now,
                versions: Vec::new(),
            };
            state.services.push((key, view.clone()));
            Ok(view)
        }

        async fn create_service_version(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: Vec<McpToolExposureInput>,
            _: OffsetDateTime,
        ) -> Result<McpServiceVersionView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn publish_service_version(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: u32,
            _: OffsetDateTime,
        ) -> Result<McpServiceView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn disable_service(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: OffsetDateTime,
        ) -> Result<McpServiceView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn enable_service(
            &self,
            _: Uuid,
            _: String,
            _: Uuid,
            _: OffsetDateTime,
        ) -> Result<McpServiceView, McpError> {
            Err(McpError::Unsupported)
        }

        async fn current_policy(
            &self,
            tenant_id: Option<Uuid>,
        ) -> Result<Option<McpPolicyReleaseView>, McpError> {
            Ok(self
                .state
                .lock()
                .expect("state")
                .policies
                .get(&key(tenant_id))
                .cloned())
        }

        async fn publish_policy(
            &self,
            _: Uuid,
            _: String,
            rules: Vec<McpPolicyRule>,
            tenant_id: Option<Uuid>,
            now: OffsetDateTime,
        ) -> Result<McpPolicyReleaseView, McpError> {
            let key = key(tenant_id);
            let mut state = self.state.lock().expect("state");
            let version = state
                .policies
                .get(&key)
                .map_or(1, |previous| previous.version + 1);
            let view = McpPolicyReleaseView {
                id: Uuid::new_v4(),
                version,
                published_at: now,
                rules,
            };
            state.policies.insert(key, view.clone());
            Ok(view)
        }
    }

    struct AllowTargets;

    #[async_trait]
    impl McpTargetValidator for AllowTargets {
        async fn validate(&self, _: &McpRestBaseUrl) -> Result<(), McpTargetError> {
            Ok(())
        }
    }

    #[derive(Default)]
    struct CountingNotifier(AtomicUsize);

    impl AssetChangeNotifier for CountingNotifier {
        fn notify(&self) -> Result<(), NotificationError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    fn service(store: Arc<FakeTenantStore>, notifier: Arc<CountingNotifier>) -> McpControlService {
        McpControlService::new(store, Arc::new(AllowTargets), notifier)
    }

    fn allow_rule(service_id: Uuid) -> McpPolicyRule {
        McpPolicyRule {
            group_id: Uuid::new_v4(),
            service_id,
            tool_version_id: None,
            action: McpAction::ServiceUse,
            effect: McpPolicyEffect::Allow,
        }
    }

    #[tokio::test]
    async fn roles_remain_platform_global_across_tenants() {
        let tenant_b = Uuid::new_v4();
        let store = Arc::new(FakeTenantStore::new(&[tenant_b]));
        let notifier = Arc::new(CountingNotifier::default());
        let service = service(store, notifier);

        let default_admin = principal("default", &[ManagementRole::PlatformAdmin]);
        let viewer = principal("default", &[ManagementRole::Viewer]);
        let outsider = principal("default", &[]);

        let created = service
            .create_service(
                &default_admin,
                "erp".to_owned(),
                Some(tenant_b),
                "req-1".to_owned(),
            )
            .await
            .expect("platform admin can create in another active tenant");
        assert_eq!(
            service
                .list_services(&viewer, Some(tenant_b))
                .await
                .expect("viewer can list target tenant")
                .into_iter()
                .map(|view| view.id)
                .collect::<Vec<_>>(),
            vec![created.id]
        );
        assert!(
            service
                .list_services(&viewer, None)
                .await
                .expect("viewer lists default")
                .is_empty()
        );

        assert_eq!(
            service
                .list_services(&outsider, Some(tenant_b))
                .await
                .unwrap_err(),
            McpError::Forbidden
        );
        assert_eq!(
            service
                .create_tool(
                    &viewer,
                    "tool".to_owned(),
                    Some(tenant_b),
                    "req-2".to_owned()
                )
                .await
                .unwrap_err(),
            McpError::Forbidden
        );
        assert_eq!(
            service
                .publish_policy(
                    &viewer,
                    vec![allow_rule(created.id)],
                    Some(tenant_b),
                    "req-3".to_owned(),
                )
                .await
                .unwrap_err(),
            McpError::Forbidden
        );
        assert!(
            service
                .current_policy(&viewer, Some(tenant_b))
                .await
                .expect("viewer reads tenant policy")
                .is_none()
        );
    }

    #[tokio::test]
    async fn tenant_scoped_creates_and_policies_are_independent_of_default() {
        let tenant_b = Uuid::new_v4();
        let store = Arc::new(FakeTenantStore::new(&[tenant_b]));
        let notifier = Arc::new(CountingNotifier::default());
        let service = service(store, notifier);
        let admin = principal("default", &[ManagementRole::PlatformAdmin]);

        let default_api = service
            .create_rest_api(
                &admin,
                "erp".to_owned(),
                "https://default.example.com".to_owned(),
                None,
                "req-default".to_owned(),
            )
            .await
            .expect("create default rest api");
        let tenant_api = service
            .create_rest_api(
                &admin,
                "erp".to_owned(),
                "https://tenant.example.com".to_owned(),
                Some(tenant_b),
                "req-b".to_owned(),
            )
            .await
            .expect("same name allowed for another tenant");

        assert_eq!(
            service
                .list_rest_apis(&admin, None)
                .await
                .expect("default list")
                .into_iter()
                .map(|view| view.id)
                .collect::<Vec<_>>(),
            vec![default_api.id]
        );
        assert_eq!(
            service
                .list_rest_apis(&admin, Some(tenant_b))
                .await
                .expect("tenant list")
                .into_iter()
                .map(|view| view.id)
                .collect::<Vec<_>>(),
            vec![tenant_api.id]
        );

        let default_policy = service
            .publish_policy(
                &admin,
                vec![allow_rule(default_api.id)],
                None,
                "req-p-default".to_owned(),
            )
            .await
            .expect("publish default policy");
        let tenant_policy = service
            .publish_policy(
                &admin,
                vec![allow_rule(tenant_api.id)],
                Some(tenant_b),
                "req-p-b".to_owned(),
            )
            .await
            .expect("publish tenant policy");
        assert_ne!(default_policy.id, tenant_policy.id);

        assert_eq!(
            service
                .current_policy(&admin, None)
                .await
                .expect("current default policy")
                .expect("default policy exists")
                .id,
            default_policy.id
        );
        assert_eq!(
            service
                .current_policy(&admin, Some(tenant_b))
                .await
                .expect("current tenant policy")
                .expect("tenant policy exists")
                .id,
            tenant_policy.id
        );
    }

    #[tokio::test]
    async fn inactive_tenant_create_fails_without_notification() {
        let disabled_tenant = Uuid::new_v4();
        let store = Arc::new(FakeTenantStore::new(&[]));
        let notifier = Arc::new(CountingNotifier::default());
        let service = service(store, notifier.clone());
        let admin = principal("default", &[ManagementRole::PlatformAdmin]);

        assert_eq!(
            service
                .create_rest_api(
                    &admin,
                    "erp".to_owned(),
                    "https://default.example.com".to_owned(),
                    Some(disabled_tenant),
                    "req-1".to_owned(),
                )
                .await
                .unwrap_err(),
            McpError::NotFound
        );
        assert_eq!(
            service
                .create_tool(
                    &admin,
                    "tool".to_owned(),
                    Some(disabled_tenant),
                    "req-2".to_owned(),
                )
                .await
                .unwrap_err(),
            McpError::NotFound
        );
        assert_eq!(
            service
                .create_service(
                    &admin,
                    "svc".to_owned(),
                    Some(disabled_tenant),
                    "req-3".to_owned(),
                )
                .await
                .unwrap_err(),
            McpError::NotFound
        );
        assert_eq!(notifier.0.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn invalid_definitions_are_rejected_before_tenant_store_write() {
        let tenant_b = Uuid::new_v4();
        let store = Arc::new(FakeTenantStore::new(&[tenant_b]));
        let notifier = Arc::new(CountingNotifier::default());
        let service = service(store, notifier.clone());
        let admin = principal("default", &[ManagementRole::PlatformAdmin]);

        assert!(
            service
                .create_rest_api(
                    &admin,
                    "erp".to_owned(),
                    "http://public.example.com".to_owned(),
                    Some(tenant_b),
                    "req-1".to_owned(),
                )
                .await
                .is_err()
        );
        let duplicate = allow_rule(Uuid::new_v4());
        assert!(matches!(
            service
                .publish_policy(
                    &admin,
                    vec![duplicate, duplicate],
                    Some(tenant_b),
                    "req-2".to_owned(),
                )
                .await,
            Err(McpError::InvalidPolicy(_))
        ));
        assert!(
            service
                .current_policy(&admin, Some(tenant_b))
                .await
                .expect("read policy")
                .is_none()
        );
        assert_eq!(notifier.0.load(Ordering::SeqCst), 0);
    }
}
