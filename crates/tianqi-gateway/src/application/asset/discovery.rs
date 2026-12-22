use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{AssetStore, AuditContext, ChannelTargetError, ChannelTargetValidator};
use crate::domain::{
    asset::{
        AssetDefinition, AssetKind, ChannelDefinition, InputModality, ProviderBaseUrl,
        ProviderDefinition, ProviderProtocol, ReasoningLevelKey,
    },
    identity::{ManagementRole, Principal},
};

const MAX_CONCURRENT_DISCOVERIES: usize = 4;
const MAX_DISCOVERIES_PER_WINDOW: u32 = 10;
const DISCOVERY_WINDOW: Duration = Duration::from_secs(60);
const MAX_THROTTLE_KEYS: usize = 1024;

/// Secret material crosses only the application/outbound port boundary.
/// It deliberately has no Debug, Clone, serde, or response representation.
pub(crate) struct ChannelApiKey(String);

impl ChannelApiKey {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ChannelConnection {
    pub(crate) channel_id: Uuid,
    pub(crate) channel_name: String,
    pub(crate) protocol: ProviderProtocol,
    pub(crate) base_url: ProviderBaseUrl,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DiscoveredReasoningLevel {
    pub(crate) level: ReasoningLevelKey,
    pub(crate) api_value: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DiscoveredModel {
    pub(crate) upstream_model: String,
    pub(crate) display_name: Option<String>,
    pub(crate) max_context_tokens: Option<u32>,
    pub(crate) max_output_tokens: Option<u32>,
    pub(crate) input_modalities: BTreeSet<InputModality>,
    pub(crate) reasoning_levels: Vec<DiscoveredReasoningLevel>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DiscoveredModels {
    pub(crate) items: Vec<DiscoveredModel>,
    pub(crate) truncated: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ChannelDiscoveryResult {
    pub(crate) channel_id: Uuid,
    pub(crate) protocol: ProviderProtocol,
    pub(crate) items: Vec<DiscoveredModel>,
    pub(crate) truncated: bool,
    pub(crate) fetched_at: OffsetDateTime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum DiscoveryError {
    #[error("management permission is required")]
    Forbidden,
    #[error("the channel was not found")]
    NotFound,
    #[error("the channel has no enabled connection")]
    ConnectionUnavailable,
    #[error("the channel connection changed")]
    ConnectionChanged,
    #[error("the channel credential is unavailable")]
    CredentialUnavailable,
    #[error("the channel does not support model discovery")]
    Unsupported,
    #[error("the upstream rejected the provider credential")]
    UpstreamUnauthorized,
    #[error("the model discovery rate limit was exceeded")]
    RateLimited,
    #[error("the upstream model discovery timed out")]
    Timeout,
    #[error("the upstream model discovery is unavailable")]
    UpstreamUnavailable,
    #[error("the upstream returned an invalid model discovery response")]
    InvalidResponse,
    #[error("asset or audit storage is unavailable")]
    StoreUnavailable,
}

impl DiscoveryError {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Forbidden => "forbidden",
            Self::NotFound => "channel_not_found",
            Self::ConnectionUnavailable => "channel_connection_unavailable",
            Self::ConnectionChanged => "channel_connection_changed",
            Self::CredentialUnavailable => "credential_unavailable",
            Self::Unsupported => "model_discovery_unsupported",
            Self::UpstreamUnauthorized => "upstream_unauthorized",
            Self::RateLimited => "model_discovery_rate_limited",
            Self::Timeout => "upstream_timeout",
            Self::UpstreamUnavailable => "upstream_unavailable",
            Self::InvalidResponse => "invalid_discovery_response",
            Self::StoreUnavailable => "discovery_store_unavailable",
        }
    }
}

#[async_trait]
pub(crate) trait CredentialResolver: Send + Sync {
    async fn resolve(
        &self,
        connection: &ChannelConnection,
    ) -> Result<ChannelApiKey, DiscoveryError>;
}

#[async_trait]
pub(crate) trait ChannelModelDiscovery: Send + Sync {
    async fn discover(
        &self,
        connection: &ChannelConnection,
        credential: &ChannelApiKey,
    ) -> Result<DiscoveredModels, DiscoveryError>;
}

#[derive(Clone, Debug)]
pub(crate) struct DiscoveryAudit {
    pub(crate) context: AuditContext,
    pub(crate) channel_id: Uuid,
    pub(crate) protocol: ProviderProtocol,
    pub(crate) result: &'static str,
    pub(crate) item_count: Option<usize>,
    pub(crate) truncated: Option<bool>,
    pub(crate) duration: Duration,
}

#[async_trait]
pub(crate) trait DiscoveryAuditStore: Send + Sync {
    async fn record(&self, audit: DiscoveryAudit) -> Result<(), DiscoveryError>;
}

#[derive(Clone)]
pub(crate) struct DiscoverChannelModels {
    store: Arc<dyn AssetStore>,
    credentials: Arc<dyn CredentialResolver>,
    discovery: Arc<dyn ChannelModelDiscovery>,
    target_validator: Arc<dyn ChannelTargetValidator>,
    audit: Arc<dyn DiscoveryAuditStore>,
    concurrency: Arc<tokio::sync::Semaphore>,
    throttle: Arc<Mutex<DiscoveryThrottle>>,
}

impl DiscoverChannelModels {
    pub(crate) fn new(
        store: Arc<dyn AssetStore>,
        credentials: Arc<dyn CredentialResolver>,
        discovery: Arc<dyn ChannelModelDiscovery>,
        target_validator: Arc<dyn ChannelTargetValidator>,
        audit: Arc<dyn DiscoveryAuditStore>,
    ) -> Self {
        Self {
            store,
            credentials,
            discovery,
            target_validator,
            audit,
            concurrency: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_DISCOVERIES)),
            throttle: Arc::new(Mutex::new(DiscoveryThrottle::default())),
        }
    }

    pub(crate) async fn discover(
        &self,
        principal: &Principal,
        channel_id: Uuid,
        request_id: String,
    ) -> Result<ChannelDiscoveryResult, DiscoveryError> {
        self.require_administrator(principal)?;
        self.check_throttle(principal.user_id, channel_id)?;
        let _permit = self
            .concurrency
            .try_acquire()
            .map_err(|_| DiscoveryError::RateLimited)?;

        let asset = self
            .store
            .asset_detail(AssetKind::Channel, channel_id)
            .await
            .map_err(|_| DiscoveryError::StoreUnavailable)?
            .ok_or(DiscoveryError::NotFound)?;
        let current = current_channel(&asset)?;
        let provider_asset = self
            .store
            .asset_detail(AssetKind::Provider, current.provider_id)
            .await
            .map_err(|_| DiscoveryError::StoreUnavailable)?
            .ok_or(DiscoveryError::ConnectionUnavailable)?;
        let provider = current_provider(&provider_asset, current.provider_id)?;
        let connection = ChannelConnection {
            channel_id,
            channel_name: asset.name.clone(),
            protocol: provider.protocol,
            base_url: provider.base_url.clone(),
        };
        let started = Instant::now();
        let result = self.execute(&connection, current, provider).await;
        let audit = DiscoveryAudit {
            context: AuditContext {
                actor_user_id: principal.user_id,
                request_id,
            },
            channel_id,
            protocol: provider.protocol,
            result: match &result {
                Ok(_) => "success",
                Err(error) => error.as_str(),
            },
            item_count: result.as_ref().ok().map(|result| result.items.len()),
            truncated: result.as_ref().ok().map(|result| result.truncated),
            duration: started.elapsed(),
        };
        self.audit.record(audit).await?;
        result
    }

    async fn execute(
        &self,
        connection: &ChannelConnection,
        expected: &ChannelDefinition,
        expected_provider: &ProviderDefinition,
    ) -> Result<ChannelDiscoveryResult, DiscoveryError> {
        self.target_validator
            .validate(&connection.base_url)
            .await
            .map_err(|error| match error {
                ChannelTargetError::Rejected => DiscoveryError::Unsupported,
                ChannelTargetError::Unavailable => DiscoveryError::UpstreamUnavailable,
            })?;
        let credential = self.credentials.resolve(connection).await?;
        let discovered = self.discovery.discover(connection, &credential).await?;

        let current = self
            .store
            .asset_detail(AssetKind::Channel, connection.channel_id)
            .await
            .map_err(|_| DiscoveryError::StoreUnavailable)?
            .ok_or(DiscoveryError::ConnectionChanged)?;
        if current_channel(&current)? != expected {
            return Err(DiscoveryError::ConnectionChanged);
        }
        let provider = self
            .store
            .asset_detail(AssetKind::Provider, expected.provider_id)
            .await
            .map_err(|_| DiscoveryError::StoreUnavailable)?
            .ok_or(DiscoveryError::ConnectionChanged)?;
        let provider = current_provider(&provider, expected.provider_id)
            .map_err(|_| DiscoveryError::ConnectionChanged)?;
        if provider != expected_provider {
            return Err(DiscoveryError::ConnectionChanged);
        }
        Ok(ChannelDiscoveryResult {
            channel_id: connection.channel_id,
            protocol: connection.protocol,
            items: discovered.items,
            truncated: discovered.truncated,
            fetched_at: OffsetDateTime::now_utc(),
        })
    }

    fn require_administrator(&self, principal: &Principal) -> Result<(), DiscoveryError> {
        if principal.has_role(ManagementRole::PlatformAdmin) {
            Ok(())
        } else {
            Err(DiscoveryError::Forbidden)
        }
    }

    fn check_throttle(&self, actor: Uuid, channel_id: Uuid) -> Result<(), DiscoveryError> {
        let mut throttle = self
            .throttle
            .lock()
            .map_err(|_| DiscoveryError::StoreUnavailable)?;
        throttle.check(actor, channel_id)
    }
}

fn current_channel(
    asset: &crate::domain::asset::Asset,
) -> Result<&ChannelDefinition, DiscoveryError> {
    if asset.disabled_at.is_some() {
        return Err(DiscoveryError::ConnectionUnavailable);
    }
    let AssetDefinition::Channel(channel) = &asset.definition else {
        return Err(DiscoveryError::NotFound);
    };
    Ok(channel)
}

fn current_provider(
    asset: &crate::domain::asset::Asset,
    expected_id: Uuid,
) -> Result<&ProviderDefinition, DiscoveryError> {
    if asset.disabled_at.is_some() || asset.id != expected_id {
        return Err(DiscoveryError::ConnectionUnavailable);
    }
    let AssetDefinition::Provider(provider) = &asset.definition else {
        return Err(DiscoveryError::ConnectionUnavailable);
    };
    Ok(provider)
}

#[derive(Default)]
struct DiscoveryThrottle {
    windows: BTreeMap<(Uuid, Uuid), DiscoveryWindow>,
}

struct DiscoveryWindow {
    started: Instant,
    count: u32,
}

impl DiscoveryThrottle {
    fn check(&mut self, actor: Uuid, channel_id: Uuid) -> Result<(), DiscoveryError> {
        let now = Instant::now();
        self.windows
            .retain(|_, window| now.duration_since(window.started) < DISCOVERY_WINDOW);
        let key = (actor, channel_id);
        if !self.windows.contains_key(&key) && self.windows.len() >= MAX_THROTTLE_KEYS {
            return Err(DiscoveryError::RateLimited);
        }
        let window = self.windows.entry(key).or_insert_with(|| DiscoveryWindow {
            started: now,
            count: 0,
        });
        if window.count >= MAX_DISCOVERIES_PER_WINDOW {
            return Err(DiscoveryError::RateLimited);
        }
        window.count += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::VecDeque,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use super::*;
    use crate::{
        application::asset::{
            AssetApplicationError, AssetListQuery, AssetPage, AssetWriteTransaction,
        },
        domain::asset::Asset,
    };

    type Events = Arc<Mutex<Vec<&'static str>>>;
    type StoreResponse = Result<Option<Asset>, AssetApplicationError>;

    #[derive(Default)]
    struct FakeStore {
        responses: Mutex<VecDeque<StoreResponse>>,
        provider_responses: Mutex<VecDeque<StoreResponse>>,
        events: Events,
        calls: AtomicUsize,
    }

    impl FakeStore {
        fn with_asset(asset: Asset) -> Self {
            let provider = provider_for_channel(&asset);
            Self::with_responses(vec![Ok(Some(asset))]).with_provider(provider)
        }

        fn with_responses(responses: Vec<StoreResponse>) -> Self {
            let provider = responses.first().and_then(|response| {
                response
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .map(provider_for_channel)
            });
            Self {
                responses: Mutex::new(responses.into()),
                provider_responses: Mutex::new(
                    provider
                        .map(|asset| vec![Ok(Some(asset))].into())
                        .unwrap_or_default(),
                ),
                ..Self::default()
            }
        }

        fn with_provider(self, provider: Asset) -> Self {
            *self.provider_responses.lock().expect("provider responses") =
                vec![Ok(Some(provider))].into();
            self
        }

        fn with_provider_responses(self, responses: Vec<StoreResponse>) -> Self {
            *self.provider_responses.lock().expect("provider responses") = responses.into();
            self
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl AssetStore for FakeStore {
        async fn list_assets(
            &self,
            _: AssetKind,
            _: AssetListQuery,
        ) -> Result<AssetPage, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn asset_detail(
            &self,
            kind: AssetKind,
            _: Uuid,
        ) -> Result<Option<Asset>, AssetApplicationError> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            let mut responses = match kind {
                AssetKind::Channel => {
                    self.events.lock().expect("events").push(if call == 1 {
                        "load"
                    } else {
                        "recheck"
                    });
                    self.responses.lock().expect("store responses")
                }
                AssetKind::Provider => self.provider_responses.lock().expect("provider responses"),
                _ => panic!("unexpected asset kind"),
            };
            if responses.len() > 1 {
                responses.pop_front().expect("nonempty responses")
            } else {
                responses.front().cloned().unwrap_or(Ok(None))
            }
        }

        async fn route_group_name(&self, _: Uuid) -> Result<Option<String>, AssetApplicationError> {
            Ok(None)
        }

        async fn begin_asset_create(
            &self,
            _: AssetKind,
        ) -> Result<Box<dyn AssetWriteTransaction>, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn begin_asset_write(
            &self,
            _: AssetKind,
            _: Uuid,
        ) -> Result<Box<dyn AssetWriteTransaction>, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn channel_credentials(
            &self,
            _: Uuid,
        ) -> Result<Vec<crate::application::asset::StoredChannelCredential>, AssetApplicationError>
        {
            Ok(Vec::new())
        }

        async fn channel_credential(
            &self,
            _: Uuid,
            _: Uuid,
        ) -> Result<Option<crate::application::asset::StoredChannelCredential>, AssetApplicationError>
        {
            Ok(None)
        }
    }

    #[derive(Default)]
    struct FakeCredentials {
        events: Events,
        calls: AtomicUsize,
        connections: Mutex<Vec<ChannelConnection>>,
        error: Mutex<Option<DiscoveryError>>,
    }

    impl FakeCredentials {
        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn fail_with(&self, error: DiscoveryError) {
            *self.error.lock().expect("credential error") = Some(error);
        }
    }

    #[async_trait]
    impl CredentialResolver for FakeCredentials {
        async fn resolve(
            &self,
            connection: &ChannelConnection,
        ) -> Result<ChannelApiKey, DiscoveryError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.events.lock().expect("events").push("credential");
            self.connections
                .lock()
                .expect("credential connections")
                .push(connection.clone());
            if let Some(error) = *self.error.lock().expect("credential error") {
                Err(error)
            } else {
                Ok(ChannelApiKey::new("test-api-key".to_owned()))
            }
        }
    }

    struct FakeDiscovery {
        events: Events,
        calls: AtomicUsize,
        result: Mutex<Result<DiscoveredModels, DiscoveryError>>,
    }

    impl FakeDiscovery {
        fn new(events: Events) -> Self {
            Self {
                events,
                calls: AtomicUsize::new(0),
                result: Mutex::new(Ok(discovered_models())),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl ChannelModelDiscovery for FakeDiscovery {
        async fn discover(
            &self,
            _: &ChannelConnection,
            credential: &ChannelApiKey,
        ) -> Result<DiscoveredModels, DiscoveryError> {
            assert_eq!(credential.as_str(), "test-api-key");
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.events.lock().expect("events").push("discover");
            self.result.lock().expect("discovery result").clone()
        }
    }

    #[derive(Default)]
    struct FakeTargetValidator {
        events: Events,
        calls: AtomicUsize,
        error: Mutex<Option<ChannelTargetError>>,
    }

    impl FakeTargetValidator {
        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl ChannelTargetValidator for FakeTargetValidator {
        async fn validate(&self, _: &ProviderBaseUrl) -> Result<(), ChannelTargetError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.events.lock().expect("events").push("validate");
            if let Some(error) = *self.error.lock().expect("target error") {
                Err(error)
            } else {
                Ok(())
            }
        }
    }

    #[derive(Default)]
    struct FakeAuditStore {
        events: Events,
        calls: AtomicUsize,
        audits: Mutex<Vec<DiscoveryAudit>>,
        error: Mutex<Option<DiscoveryError>>,
    }

    impl FakeAuditStore {
        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn fail_with(&self, error: DiscoveryError) {
            *self.error.lock().expect("audit error") = Some(error);
        }
    }

    #[async_trait]
    impl DiscoveryAuditStore for FakeAuditStore {
        async fn record(&self, audit: DiscoveryAudit) -> Result<(), DiscoveryError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.events.lock().expect("events").push("audit");
            self.audits.lock().expect("audits").push(audit);
            if let Some(error) = *self.error.lock().expect("audit error") {
                Err(error)
            } else {
                Ok(())
            }
        }
    }

    struct Fixture {
        service: DiscoverChannelModels,
        store: Arc<FakeStore>,
        credentials: Arc<FakeCredentials>,
        discovery: Arc<FakeDiscovery>,
        target_validator: Arc<FakeTargetValidator>,
        audit: Arc<FakeAuditStore>,
        events: Events,
    }

    impl Fixture {
        fn new(mut store: FakeStore) -> Self {
            let events = Events::default();
            store.events = events.clone();
            let store = Arc::new(store);
            let credentials = Arc::new(FakeCredentials {
                events: events.clone(),
                ..FakeCredentials::default()
            });
            let discovery = Arc::new(FakeDiscovery::new(events.clone()));
            let target_validator = Arc::new(FakeTargetValidator {
                events: events.clone(),
                ..FakeTargetValidator::default()
            });
            let audit = Arc::new(FakeAuditStore {
                events: events.clone(),
                ..FakeAuditStore::default()
            });
            let service = DiscoverChannelModels::new(
                store.clone(),
                credentials.clone(),
                discovery.clone(),
                target_validator.clone(),
                audit.clone(),
            );
            Self {
                service,
                store,
                credentials,
                discovery,
                target_validator,
                audit,
                events,
            }
        }

        fn assert_no_execution(&self) {
            assert_eq!(self.target_validator.calls(), 0);
            assert_eq!(self.credentials.calls(), 0);
            assert_eq!(self.discovery.calls(), 0);
            assert_eq!(self.audit.calls(), 0);
        }
    }

    fn principal(role: ManagementRole) -> Principal {
        Principal {
            user_id: Uuid::new_v4(),
            subject: "discovery-test".to_owned(),
            tenant: "default".to_owned(),
            roles: BTreeSet::from([role]),
        }
    }

    fn channel_definition() -> ChannelDefinition {
        ChannelDefinition {
            provider_id: Uuid::new_v4(),
            account_label: Some("primary".to_owned()),
            plan_label: None,
            models: Vec::new(),
        }
    }

    fn channel_asset() -> Asset {
        channel_asset_with(channel_definition())
    }

    fn channel_asset_with(definition: ChannelDefinition) -> Asset {
        Asset::create(
            Uuid::new_v4(),
            "default".to_owned(),
            AssetKind::Channel,
            "primary".to_owned(),
            AssetDefinition::Channel(definition),
            OffsetDateTime::UNIX_EPOCH,
        )
        .expect("channel asset")
    }

    fn provider_for_channel(channel: &Asset) -> Asset {
        let AssetDefinition::Channel(definition) = &channel.definition else {
            panic!("channel definition expected");
        };
        Asset::create(
            definition.provider_id,
            "default".to_owned(),
            AssetKind::Provider,
            "provider".to_owned(),
            AssetDefinition::Provider(ProviderDefinition {
                display_name: None,
                protocol: ProviderProtocol::OpenAiCompatible,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid URL"),
                models: Vec::new(),
            }),
            OffsetDateTime::UNIX_EPOCH,
        )
        .expect("provider asset")
    }

    fn discovered_models() -> DiscoveredModels {
        DiscoveredModels {
            items: vec![DiscoveredModel {
                upstream_model: "upstream-chat".to_owned(),
                display_name: Some("Upstream Chat".to_owned()),
                max_context_tokens: Some(128_000),
                max_output_tokens: Some(4_096),
                input_modalities: BTreeSet::from([InputModality::Text, InputModality::Image]),
                reasoning_levels: vec![DiscoveredReasoningLevel {
                    level: ReasoningLevelKey::High,
                    api_value: "high".to_owned(),
                }],
            }],
            truncated: true,
        }
    }

    #[tokio::test]
    async fn viewer_and_auditor_are_forbidden_before_every_port() {
        let fixture = Fixture::new(FakeStore::default());
        let provider_id = Uuid::new_v4();

        for role in [ManagementRole::Viewer, ManagementRole::Auditor] {
            let result = fixture
                .service
                .discover(&principal(role), provider_id, "req-forbidden".to_owned())
                .await;
            assert_eq!(result.err(), Some(DiscoveryError::Forbidden));
        }

        assert_eq!(fixture.store.calls(), 0);
        fixture.assert_no_execution();
    }

    #[tokio::test]
    async fn missing_provider_does_not_reach_execution_ports() {
        let fixture = Fixture::new(FakeStore::default());
        let result = fixture
            .service
            .discover(
                &principal(ManagementRole::PlatformAdmin),
                Uuid::new_v4(),
                "req-missing".to_owned(),
            )
            .await;

        assert_eq!(result.err(), Some(DiscoveryError::NotFound));
        assert_eq!(fixture.store.calls(), 1);
        fixture.assert_no_execution();
    }

    #[tokio::test]
    async fn disabled_provider_is_rejected() {
        let mut asset = channel_asset();
        let provider_id = asset.id;
        asset.disabled_at = Some(OffsetDateTime::UNIX_EPOCH);
        let fixture = Fixture::new(FakeStore::with_asset(asset));
        let result = fixture
            .service
            .discover(
                &principal(ManagementRole::PlatformAdmin),
                provider_id,
                "req-disabled".to_owned(),
            )
            .await;

        assert_eq!(result.err(), Some(DiscoveryError::ConnectionUnavailable));
        assert_eq!(fixture.store.calls(), 1);
        fixture.assert_no_execution();
    }

    #[tokio::test]
    async fn success_orders_execution_rechecks_the_connection_and_records_the_result() {
        let asset = channel_asset();
        let provider_id = asset.id;
        let fixture = Fixture::new(FakeStore::with_asset(asset));
        let actor = principal(ManagementRole::PlatformAdmin);
        let before = OffsetDateTime::now_utc();
        let wall_started = Instant::now();

        let result = fixture
            .service
            .discover(&actor, provider_id, "req-success".to_owned())
            .await
            .expect("discovery succeeds");
        let wall_elapsed = wall_started.elapsed();
        let after = OffsetDateTime::now_utc();

        let expected = discovered_models();
        assert_eq!(result.channel_id, provider_id);
        assert_eq!(result.protocol, ProviderProtocol::OpenAiCompatible);
        assert_eq!(result.items, expected.items);
        assert_eq!(result.truncated, expected.truncated);
        assert!(result.fetched_at >= before && result.fetched_at <= after);
        assert_eq!(fixture.store.calls(), 4);
        assert_eq!(fixture.target_validator.calls(), 1);
        assert_eq!(fixture.credentials.calls(), 1);
        assert_eq!(fixture.discovery.calls(), 1);
        assert_eq!(fixture.audit.calls(), 1);
        assert_eq!(
            fixture.events.lock().expect("events").as_slice(),
            &[
                "load",
                "validate",
                "credential",
                "discover",
                "recheck",
                "audit"
            ]
        );

        let connections = fixture
            .credentials
            .connections
            .lock()
            .expect("credential connections");
        assert_eq!(connections.len(), 1);
        let connection = &connections[0];
        assert_eq!(connection.channel_id, provider_id);
        assert_eq!(connection.channel_name, "primary");

        let audits = fixture.audit.audits.lock().expect("audits");
        assert_eq!(audits.len(), 1);
        let audit = &audits[0];
        assert_eq!(audit.context.actor_user_id, actor.user_id);
        assert_eq!(audit.context.request_id, "req-success");
        assert_eq!(audit.channel_id, provider_id);
        assert_eq!(audit.protocol, ProviderProtocol::OpenAiCompatible);
        assert_eq!(audit.result, "success");
        assert_eq!(audit.item_count, Some(1));
        assert_eq!(audit.truncated, Some(true));
        assert!(audit.duration <= wall_elapsed);
    }

    #[tokio::test]
    async fn credential_failure_never_reaches_the_upstream() {
        let asset = channel_asset();
        let provider_id = asset.id;
        let fixture = Fixture::new(FakeStore::with_asset(asset));
        fixture
            .credentials
            .fail_with(DiscoveryError::CredentialUnavailable);

        let result = fixture
            .service
            .discover(
                &principal(ManagementRole::PlatformAdmin),
                provider_id,
                "req-credential".to_owned(),
            )
            .await;

        assert_eq!(result.err(), Some(DiscoveryError::CredentialUnavailable));
        assert_eq!(fixture.store.calls(), 2);
        assert_eq!(fixture.target_validator.calls(), 1);
        assert_eq!(fixture.credentials.calls(), 1);
        assert_eq!(fixture.discovery.calls(), 0);
        assert_eq!(fixture.audit.calls(), 1);
        assert_eq!(
            fixture.events.lock().expect("events").as_slice(),
            &["load", "validate", "credential", "audit"]
        );
        let audits = fixture.audit.audits.lock().expect("audits");
        assert_eq!(audits[0].result, "credential_unavailable");
        assert_eq!(audits[0].item_count, None);
        assert_eq!(audits[0].truncated, None);
    }

    #[tokio::test]
    async fn a_connection_change_during_discovery_returns_connection_changed() {
        let original = channel_asset();
        let provider_id = original.id;
        let mut changed = channel_asset_with(ChannelDefinition {
            provider_id: Uuid::new_v4(),
            account_label: Some("changed".to_owned()),
            plan_label: None,
            models: Vec::new(),
        });
        changed.id = provider_id;
        let fixture = Fixture::new(FakeStore::with_responses(vec![
            Ok(Some(original)),
            Ok(Some(changed)),
        ]));

        let result = fixture
            .service
            .discover(
                &principal(ManagementRole::PlatformAdmin),
                provider_id,
                "req-changed".to_owned(),
            )
            .await;

        assert_eq!(result.err(), Some(DiscoveryError::ConnectionChanged));
        assert_eq!(fixture.store.calls(), 3);
        assert_eq!(fixture.discovery.calls(), 1);
        assert_eq!(
            fixture.events.lock().expect("events").as_slice(),
            &[
                "load",
                "validate",
                "credential",
                "discover",
                "recheck",
                "audit"
            ]
        );
        let audits = fixture.audit.audits.lock().expect("audits");
        assert_eq!(audits[0].result, "channel_connection_changed");
        assert_eq!(audits[0].item_count, None);
        assert_eq!(audits[0].truncated, None);
    }

    #[tokio::test]
    async fn a_provider_change_during_discovery_returns_connection_changed() {
        let channel = channel_asset();
        let channel_id = channel.id;
        let original_provider = provider_for_channel(&channel);
        let mut changed_provider = original_provider.clone();
        let AssetDefinition::Provider(definition) = &mut changed_provider.definition else {
            unreachable!()
        };
        definition.base_url =
            ProviderBaseUrl::parse("https://changed.example.com").expect("valid changed URL");
        let fixture = Fixture::new(FakeStore::with_asset(channel).with_provider_responses(vec![
            Ok(Some(original_provider)),
            Ok(Some(changed_provider)),
        ]));

        let result = fixture
            .service
            .discover(
                &principal(ManagementRole::PlatformAdmin),
                channel_id,
                "req-provider-changed".to_owned(),
            )
            .await;

        assert_eq!(result.err(), Some(DiscoveryError::ConnectionChanged));
        assert_eq!(fixture.store.calls(), 4);
        assert_eq!(fixture.discovery.calls(), 1);
        let audits = fixture.audit.audits.lock().expect("audits");
        assert_eq!(audits[0].result, "channel_connection_changed");
    }

    #[tokio::test]
    async fn audit_failure_does_not_return_a_false_success() {
        let asset = channel_asset();
        let provider_id = asset.id;
        let fixture = Fixture::new(FakeStore::with_asset(asset));
        fixture.audit.fail_with(DiscoveryError::StoreUnavailable);

        let result = fixture
            .service
            .discover(
                &principal(ManagementRole::PlatformAdmin),
                provider_id,
                "req-audit-failure".to_owned(),
            )
            .await;

        assert_eq!(result.err(), Some(DiscoveryError::StoreUnavailable));
        assert_eq!(fixture.discovery.calls(), 1);
        assert_eq!(fixture.audit.calls(), 1);
        let audits = fixture.audit.audits.lock().expect("audits");
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].result, "success");
    }

    #[tokio::test]
    async fn throttle_is_bounded_and_rate_limits_before_storage() {
        // The throttle uses std::time::Instant, so Tokio's paused clock cannot advance it.
        // Exercise the window by count without advancing time.
        let asset = channel_asset();
        let provider_id = asset.id;
        let fixture = Fixture::new(FakeStore::with_asset(asset));
        let actor = principal(ManagementRole::PlatformAdmin);

        for _ in 0..MAX_DISCOVERIES_PER_WINDOW {
            fixture
                .service
                .discover(&actor, provider_id, "req-within-window".to_owned())
                .await
                .expect("request within the discovery window succeeds");
        }
        let store_calls = fixture.store.calls();
        let target_calls = fixture.target_validator.calls();
        let credential_calls = fixture.credentials.calls();
        let discovery_calls = fixture.discovery.calls();
        let audit_calls = fixture.audit.calls();

        let result = fixture
            .service
            .discover(&actor, provider_id, "req-rate-limited".to_owned())
            .await;

        assert_eq!(result.err(), Some(DiscoveryError::RateLimited));
        assert_eq!(fixture.store.calls(), store_calls);
        assert_eq!(fixture.target_validator.calls(), target_calls);
        assert_eq!(fixture.credentials.calls(), credential_calls);
        assert_eq!(fixture.discovery.calls(), discovery_calls);
        assert_eq!(fixture.audit.calls(), audit_calls);
        assert_eq!(
            store_calls,
            4 * usize::try_from(MAX_DISCOVERIES_PER_WINDOW).expect("window size fits usize")
        );
    }
}
