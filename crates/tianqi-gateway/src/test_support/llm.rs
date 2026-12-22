use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use sha2::{Digest as _, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    application::{
        asset::{
            AssetApplicationError, AssetSnapshotService, AssetSnapshotStore, ChannelTargetError,
            ChannelTargetValidator,
        },
        llm::{
            AccessTokenVerifier, AccountModelView, AnthropicProvider, AnthropicRequest,
            AnthropicResponse, ApiKeyPolicyView, ApiKeyRouteGroupView, ApiKeyService, ApiKeyStore,
            ApiKeyView, AuthenticatedApiKey, BalanceView, BeginMessage, BegunMessage,
            DataPlaneAuthenticator, DataPlaneIdentityStore, FinishMessage, GovernanceService,
            GovernanceStore, GroupView, LlmError, MessageCredentialResolver, MessageStore,
            MessageTarget, MessagesService, MessagesTimeouts, NewApiKey, ProviderError,
            ProviderErrorKind, QuotaAdjustment, ResolvedMessageCredential, UsagePage,
            VerifiedAccessToken,
        },
    },
    domain::{
        asset::ProviderBaseUrl,
        identity::{User, UserStatus},
        pricing::{Currency, ModelPricing},
        snapshot::{McpSnapshotData, RouteSelection, SnapshotData},
    },
    state::{AppState, LlmServices},
};

const TEST_USER_ID: Uuid = Uuid::from_u128(0x1000);

struct FixtureModel {
    id: Uuid,
    name: &'static str,
    display_name: Option<&'static str>,
    max_context_tokens: u32,
    max_request_bytes: u32,
    granted: bool,
    disabled: bool,
}

#[derive(Default)]
struct PolicyState {
    tenant_enabled: bool,
    user_enabled: bool,
}

struct MemoryGovernanceStore {
    policy: Mutex<PolicyState>,
    models: Vec<FixtureModel>,
}

impl Default for MemoryGovernanceStore {
    fn default() -> Self {
        Self {
            policy: Mutex::new(PolicyState::default()),
            models: vec![
                FixtureModel {
                    id: Uuid::from_u128(0x2002),
                    name: "zeta-chat",
                    display_name: None,
                    max_context_tokens: 64_000,
                    max_request_bytes: 1_048_576,
                    granted: true,
                    disabled: false,
                },
                FixtureModel {
                    id: Uuid::from_u128(0x2001),
                    name: "alpha-chat",
                    display_name: Some("Alpha Chat"),
                    max_context_tokens: 32_000,
                    max_request_bytes: 262_144,
                    granted: true,
                    disabled: false,
                },
                FixtureModel {
                    id: Uuid::from_u128(0x2003),
                    name: "ungranted-chat",
                    display_name: None,
                    max_context_tokens: 32_000,
                    max_request_bytes: 262_144,
                    granted: false,
                    disabled: false,
                },
                FixtureModel {
                    id: Uuid::from_u128(0x2004),
                    name: "disabled-chat",
                    display_name: None,
                    max_context_tokens: 32_000,
                    max_request_bytes: 262_144,
                    granted: true,
                    disabled: true,
                },
            ],
        }
    }
}

fn lock_policy(
    store: &MemoryGovernanceStore,
) -> Result<std::sync::MutexGuard<'_, PolicyState>, LlmError> {
    store.policy.lock().map_err(|_| LlmError::StoreUnavailable)
}

#[async_trait]
impl GovernanceStore for MemoryGovernanceStore {
    async fn account_models(
        &self,
        user_id: Uuid,
        route_group_id: Option<Uuid>,
    ) -> Result<Vec<AccountModelView>, LlmError> {
        if user_id != TEST_USER_ID {
            return Ok(Vec::new());
        }
        if route_group_id.is_some_and(|group_id| group_id != super::MCP_TEST_GROUP_ID) {
            return Ok(Vec::new());
        }
        Ok(self
            .models
            .iter()
            .filter(|model| model.granted && !model.disabled)
            .map(|model| AccountModelView {
                id: model.id,
                name: model.name.to_owned(),
                display_name: model.display_name.map(str::to_owned),
                created_at: OffsetDateTime::from_unix_timestamp(1_700_000_000)
                    .expect("valid fixture timestamp"),
                max_context_tokens: model.max_context_tokens,
                max_request_bytes: model.max_request_bytes,
                pricing: ModelPricing {
                    currency: Currency::Cny,
                    input: 1_000_000,
                    output: 1_000_000,
                    cache_creation_input: 0,
                    cache_read_input: 0,
                },
            })
            .collect())
    }

    async fn api_key_policy(&self, user_id: Uuid) -> Result<ApiKeyPolicyView, LlmError> {
        if user_id != TEST_USER_ID {
            return Err(LlmError::NotFound);
        }
        let policy = lock_policy(self)?;
        Ok(ApiKeyPolicyView {
            tenant_enabled: policy.tenant_enabled,
            user_enabled: policy.user_enabled,
        })
    }

    async fn tenant_api_keys_enabled(&self) -> Result<bool, LlmError> {
        Ok(lock_policy(self)?.tenant_enabled)
    }

    async fn set_tenant_api_keys_enabled(
        &self,
        _: Uuid,
        enabled: bool,
        _: String,
    ) -> Result<(), LlmError> {
        lock_policy(self)?.tenant_enabled = enabled;
        Ok(())
    }

    async fn set_user_api_keys_enabled(
        &self,
        _: Uuid,
        target_user_id: Uuid,
        enabled: bool,
        _: String,
    ) -> Result<(), LlmError> {
        if target_user_id != TEST_USER_ID {
            return Err(LlmError::NotFound);
        }
        lock_policy(self)?.user_enabled = enabled;
        Ok(())
    }

    async fn list_groups(&self) -> Result<Vec<GroupView>, LlmError> {
        Ok(Vec::new())
    }

    async fn replace_group_models(
        &self,
        _: Uuid,
        _: Uuid,
        _: Vec<Uuid>,
        _: String,
    ) -> Result<GroupView, LlmError> {
        Err(LlmError::NotFound)
    }

    async fn quota(&self, _: Uuid) -> Result<Vec<BalanceView>, LlmError> {
        Ok(vec![
            BalanceView {
                currency: Currency::Cny,
                balance: 0,
                reserved: 0,
            },
            BalanceView {
                currency: Currency::Usd,
                balance: 0,
                reserved: 0,
            },
        ])
    }

    async fn adjust_quota(&self, _: QuotaAdjustment) -> Result<Vec<BalanceView>, LlmError> {
        Err(LlmError::NotFound)
    }

    async fn usage(&self, _: Uuid, page: u64, page_size: u64) -> Result<UsagePage, LlmError> {
        Ok(UsagePage {
            items: Vec::new(),
            page,
            page_size,
            total: 0,
        })
    }
}

struct UnavailableLlm;

struct StaticDataPlaneIdentity;

fn data_plane_user() -> User {
    User {
        id: TEST_USER_ID,
        issuer: "https://dex.example.test".to_owned(),
        subject: "test-subject".to_owned(),
        email: Some("user@example.test".to_owned()),
        display_name: "Test User".to_owned(),
        source: "oidc".to_owned(),
        tenant: "default".to_owned(),
        status: UserStatus::Active,
        roles: Default::default(),
        group_ids: vec![super::MCP_TEST_GROUP_ID],
        groups: vec!["platform".to_owned()],
        last_login_at: None,
        session_count: 0,
    }
}

#[async_trait]
impl AccessTokenVerifier for StaticDataPlaneIdentity {
    async fn verify(&self, token: &str) -> Result<VerifiedAccessToken, LlmError> {
        if token != "test-oidc-access-token" {
            return Err(LlmError::Unauthenticated);
        }
        Ok(VerifiedAccessToken {
            issuer: "https://dex.example.test".to_owned(),
            subject: "test-subject".to_owned(),
        })
    }
}

#[async_trait]
impl DataPlaneIdentityStore for StaticDataPlaneIdentity {
    async fn api_key_user(
        &self,
        token_hash: [u8; 32],
    ) -> Result<Option<AuthenticatedApiKey>, LlmError> {
        let expected_unbound: [u8; 32] =
            Sha256::digest(format!("tq_sk_{}", "a".repeat(43)).as_bytes()).into();
        let expected_bound: [u8; 32] =
            Sha256::digest(format!("tq_sk_{}", "b".repeat(43)).as_bytes()).into();
        if token_hash == expected_unbound {
            return Ok(Some(AuthenticatedApiKey {
                id: Uuid::from_u128(0x3000),
                route_group_id: None,
                user: data_plane_user(),
            }));
        }
        if token_hash == expected_bound {
            return Ok(Some(AuthenticatedApiKey {
                id: Uuid::from_u128(0x3001),
                route_group_id: Some(Uuid::from_u128(0x9999)),
                user: data_plane_user(),
            }));
        }
        Ok(None)
    }

    async fn oidc_user(&self, issuer: &str, subject: &str) -> Result<Option<User>, LlmError> {
        if issuer != "https://dex.example.test" || subject != "test-subject" {
            return Ok(None);
        }
        Ok(Some(data_plane_user()))
    }

    async fn touch_api_key(&self, _: Uuid, _: OffsetDateTime) -> Result<(), LlmError> {
        Ok(())
    }
}

#[async_trait]
impl AccessTokenVerifier for UnavailableLlm {
    async fn verify(&self, _: &str) -> Result<VerifiedAccessToken, LlmError> {
        Err(LlmError::Unauthenticated)
    }
}

#[async_trait]
impl DataPlaneIdentityStore for UnavailableLlm {
    async fn api_key_user(&self, _: [u8; 32]) -> Result<Option<AuthenticatedApiKey>, LlmError> {
        Ok(None)
    }

    async fn oidc_user(&self, _: &str, _: &str) -> Result<Option<User>, LlmError> {
        Ok(None)
    }

    async fn touch_api_key(&self, _: Uuid, _: OffsetDateTime) -> Result<(), LlmError> {
        Err(LlmError::StoreUnavailable)
    }
}

#[async_trait]
impl ApiKeyStore for UnavailableLlm {
    async fn list_api_keys(&self, _: Uuid) -> Result<Vec<ApiKeyView>, LlmError> {
        Ok(Vec::new())
    }

    async fn create_api_key(&self, _: NewApiKey) -> Result<ApiKeyView, LlmError> {
        Err(LlmError::StoreUnavailable)
    }

    async fn available_route_groups(&self, _: Uuid) -> Result<Vec<ApiKeyRouteGroupView>, LlmError> {
        Ok(Vec::new())
    }

    async fn revoke_api_key(&self, _: Uuid, _: Uuid, _: String) -> Result<bool, LlmError> {
        Ok(false)
    }
}

#[async_trait]
impl MessageStore for UnavailableLlm {
    async fn begin_message(&self, _: BeginMessage) -> Result<BegunMessage, LlmError> {
        Err(LlmError::StoreUnavailable)
    }

    async fn attach_message_target(&self, _: MessageTarget) -> Result<(), LlmError> {
        Err(LlmError::StoreUnavailable)
    }

    async fn finish_message(&self, _: FinishMessage) -> Result<(), LlmError> {
        Err(LlmError::StoreUnavailable)
    }
}

#[async_trait]
impl MessageCredentialResolver for UnavailableLlm {
    async fn resolve_message(
        &self,
        _: &RouteSelection,
    ) -> Result<ResolvedMessageCredential, LlmError> {
        Err(LlmError::CredentialUnavailable)
    }
}

#[async_trait]
impl AnthropicProvider for UnavailableLlm {
    async fn execute(&self, _: AnthropicRequest<'_>) -> Result<AnthropicResponse, ProviderError> {
        Err(ProviderError::before_send(ProviderErrorKind::Unavailable))
    }
}

struct EmptySnapshotStore;

#[async_trait]
impl AssetSnapshotStore for EmptySnapshotStore {
    async fn load_snapshot(&self) -> Result<SnapshotData, AssetApplicationError> {
        Ok(SnapshotData {
            revision: 0,
            assets: Vec::new(),
            mcp: McpSnapshotData::default(),
        })
    }
}

struct AllowTargets;

#[async_trait]
impl ChannelTargetValidator for AllowTargets {
    async fn validate(&self, _: &ProviderBaseUrl) -> Result<(), ChannelTargetError> {
        Ok(())
    }
}

/// Creates an active session with an isolated governance fake for public HTTP tests.
#[doc(hidden)]
pub fn authenticated_governance_state(roles: &[&str]) -> (AppState, String) {
    let (state, token) = super::authenticated_state(roles);
    let unavailable = Arc::new(UnavailableLlm);
    let snapshot = Arc::new(AssetSnapshotService::new(
        Arc::new(EmptySnapshotStore),
        Arc::new(AllowTargets),
        Duration::from_secs(120),
    ));
    let services = LlmServices {
        authenticator: DataPlaneAuthenticator::new(unavailable.clone(), unavailable.clone()),
        messages: MessagesService::new(
            snapshot,
            unavailable.clone(),
            unavailable.clone(),
            unavailable.clone(),
            1,
            MessagesTimeouts {
                idle: Duration::from_secs(60),
                total: Duration::from_secs(15 * 60),
            },
        ),
        api_keys: ApiKeyService::new(unavailable),
        governance: GovernanceService::new(Arc::new(MemoryGovernanceStore::default())),
    };
    (state.with_llm_services(services), token)
}

/// Creates data-plane credentials backed by the same isolated model grants.
#[doc(hidden)]
pub fn authenticated_data_plane_state() -> (AppState, String) {
    let (state, _) = authenticated_governance_state(&[]);
    let services = state.llm().expect("governance services").clone();
    let identity = Arc::new(StaticDataPlaneIdentity);
    let services = LlmServices {
        authenticator: DataPlaneAuthenticator::new(identity.clone(), identity),
        ..services
    };
    (
        state.with_llm_services(services),
        format!("tq_sk_{}", "a".repeat(43)),
    )
}
