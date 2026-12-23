use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use futures_util::StreamExt as _;
use time::OffsetDateTime;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use uuid::Uuid;

use super::{
    AnthropicProvider, AnthropicRequest, AnthropicResponse, BeginMessage, BegunMessage, BlockDelta,
    ContentBlock, DataPlanePrincipal, FinishMessage, LlmError, MessageCommand,
    MessageCredentialResolver, MessageEvent, MessageResult, MessageRole, MessageStore,
    MessageTarget, MessageTerminalStatus, MessagesTimeouts, ProviderError, ProviderErrorKind,
    ThinkingConfig, is_valid_base64_image,
};
use crate::{
    application::asset::{AssetSnapshotService, SnapshotUseError},
    domain::{
        asset::InputModality,
        asset::ProviderProtocol,
        quota::TokenUsage,
        snapshot::{ModelTarget, RouteSelection, SnapshotResolveError},
    },
};

const STREAM_QUEUE_EVENTS: usize = 16;

struct FinishTiming {
    first_byte_at: Option<OffsetDateTime>,
    started: Instant,
    ttft_ms: Option<u64>,
}

pub(crate) enum MessageInvocation {
    Complete(MessageResult),
    Stream {
        logical_model: String,
        events: mpsc::Receiver<Result<MessageEvent, LlmError>>,
    },
}

#[derive(Clone)]
pub(crate) struct MessagesService {
    snapshot: Arc<AssetSnapshotService>,
    store: Arc<dyn MessageStore>,
    credentials: Arc<dyn MessageCredentialResolver>,
    provider: Arc<dyn AnthropicProvider>,
    route_counter: Arc<AtomicU64>,
    concurrency: Arc<Semaphore>,
    timeouts: MessagesTimeouts,
}

impl MessagesService {
    pub(crate) fn new(
        snapshot: Arc<AssetSnapshotService>,
        store: Arc<dyn MessageStore>,
        credentials: Arc<dyn MessageCredentialResolver>,
        provider: Arc<dyn AnthropicProvider>,
        max_concurrency: usize,
        timeouts: MessagesTimeouts,
    ) -> Self {
        Self {
            snapshot,
            store,
            credentials,
            provider,
            route_counter: Arc::new(AtomicU64::new(0)),
            concurrency: Arc::new(Semaphore::new(max_concurrency.max(1))),
            timeouts,
        }
    }

    pub(crate) async fn invoke(
        &self,
        principal: DataPlanePrincipal,
        request_id: String,
        command: MessageCommand,
    ) -> Result<MessageInvocation, LlmError> {
        let permit = self
            .concurrency
            .clone()
            .try_acquire_owned()
            .map_err(|_| LlmError::RateLimited)?;
        let tenant = principal.user.tenant.as_str();
        let snapshot = self
            .snapshot
            .current_for_tenant(tenant)
            .map_err(map_snapshot_error)?;
        let model = snapshot
            .model_target_for_tenant(tenant, &command.logical_model)
            .ok_or(LlmError::NotFound)?;
        validate_command(&command, model)?;
        let request_bytes =
            u64::try_from(command.request_bytes).map_err(|_| LlmError::InvalidRequest)?;
        let reserved_micros = model
            .pricing
            .reservation(command.max_tokens, model.max_context_tokens, request_bytes)
            .map_err(|_| LlmError::InvalidRequest)?;
        let begun = self
            .store
            .begin_message(BeginMessage {
                request_id,
                user_id: principal.user.id,
                auth_method: principal.method,
                api_key_id: principal.api_key_id,
                api_key_route_group_id: principal.api_key_route_group_id,
                model_id: model.id,
                logical_model: command.logical_model.clone(),
                max_tokens: i64::from(command.max_tokens),
                pricing: model.pricing,
                reserved_micros,
                created_at: OffsetDateTime::now_utc(),
            })
            .await?;
        let call_id = begun.call_id;
        let started = Instant::now();
        let prepared = self
            .prepare(
                &snapshot,
                tenant,
                &command,
                model,
                &begun,
                principal.api_key_route_group_id,
            )
            .await;
        let (target, credential) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                self.finish(
                    begun.call_id,
                    MessageTerminalStatus::Failed,
                    Some(error.as_str()),
                    TokenUsage::default(),
                    FinishTiming {
                        first_byte_at: None,
                        started,
                        ttft_ms: None,
                    },
                )
                .await?;
                return Err(error);
            }
        };
        let response = self
            .provider
            .execute(AnthropicRequest {
                target: &target,
                logical_model: &command.logical_model,
                credential: &credential.api_key,
                messages: &command.messages,
                system: command.system.as_deref(),
                tools: &command.tools,
                thinking: command.thinking,
                max_tokens: command.max_tokens,
                stream: command.stream,
            })
            .await;
        match response {
            Ok(AnthropicResponse::Complete(mut result)) if !command.stream => {
                result.logical_model.clone_from(&command.logical_model);
                self.finish(
                    call_id,
                    MessageTerminalStatus::Succeeded,
                    None,
                    result.usage,
                    FinishTiming {
                        first_byte_at: None,
                        started,
                        ttft_ms: None,
                    },
                )
                .await?;
                Ok(MessageInvocation::Complete(result))
            }
            Ok(AnthropicResponse::Stream(stream)) if command.stream => {
                let (sender, receiver) = mpsc::channel(STREAM_QUEUE_EVENTS);
                let this = self.clone();
                let logical_model = command.logical_model.clone();
                tokio::spawn(async move {
                    this.run_stream(call_id, stream, sender, permit, started)
                        .await;
                });
                Ok(MessageInvocation::Stream {
                    logical_model,
                    events: receiver,
                })
            }
            Ok(_) => {
                drop(permit);
                self.finish(
                    call_id,
                    MessageTerminalStatus::Unknown,
                    Some(LlmError::InvalidUpstreamResponse.as_str()),
                    TokenUsage::default(),
                    FinishTiming {
                        first_byte_at: None,
                        started,
                        ttft_ms: None,
                    },
                )
                .await?;
                Err(LlmError::InvalidUpstreamResponse)
            }
            Err(error) => {
                drop(permit);
                let mapped = map_provider_error(error);
                let status = if error.before_send
                    || matches!(
                        error.kind,
                        ProviderErrorKind::Unauthorized
                            | ProviderErrorKind::RateLimited
                            | ProviderErrorKind::Rejected
                    ) {
                    MessageTerminalStatus::Failed
                } else {
                    MessageTerminalStatus::Unknown
                };
                self.finish(
                    call_id,
                    status,
                    Some(mapped.as_str()),
                    TokenUsage::default(),
                    FinishTiming {
                        first_byte_at: None,
                        started,
                        ttft_ms: None,
                    },
                )
                .await?;
                Err(mapped)
            }
        }
    }

    async fn prepare(
        &self,
        snapshot: &crate::domain::snapshot::AssetSnapshot,
        tenant: &str,
        command: &MessageCommand,
        model: ModelTarget,
        begun: &BegunMessage,
        api_key_group_id: Option<Uuid>,
    ) -> Result<(RouteSelection, super::ResolvedMessageCredential), LlmError> {
        let ticket = self.route_counter.fetch_add(1, Ordering::Relaxed);
        let required_modalities = required_input_modalities(command);
        let target = snapshot
            .select_route_for_groups_in_tenant(
                tenant,
                &command.logical_model,
                ticket,
                &required_modalities,
                &begun.authorized_group_ids,
                api_key_group_id,
            )
            .map_err(|error| match error {
                SnapshotResolveError::InputModalityUnavailable => {
                    LlmError::UnsupportedInputModality
                }
                SnapshotResolveError::ModelNotFound | SnapshotResolveError::RouteUnavailable => {
                    LlmError::RouteUnavailable
                }
            })?;
        if target.model_id != model.id {
            return Err(LlmError::RouteUnavailable);
        }
        let requires_thinking = command.thinking.is_some_and(ThinkingConfig::is_enabled)
            || command.messages.iter().any(|message| {
                message.content.iter().any(|block| {
                    matches!(
                        block,
                        ContentBlock::Thinking { .. } | ContentBlock::RedactedThinking { .. }
                    )
                })
            });
        if requires_thinking && target.protocol != ProviderProtocol::AnthropicMessages {
            return Err(LlmError::UnsupportedThinking);
        }
        if command.max_tokens > target.max_output_tokens
            || command.max_tokens >= target.max_context_tokens
            || command.max_tokens >= model.max_context_tokens
        {
            return Err(LlmError::InvalidRequest);
        }
        let credential = self.credentials.resolve_message(&target).await?;
        self.store
            .attach_message_target(MessageTarget {
                call_id: begun.call_id,
                route_id: target.route_id,
                snapshot_revision: snapshot.revision(),
                channel_id: target.channel_id,
                channel_model_id: target.channel_model_id,
                credential_id: credential.credential_id,
                upstream_started_at: OffsetDateTime::now_utc(),
                matched_group_id: target.matched_group_id,
                route_selection: target.selection,
                route_priority: target.route_priority,
            })
            .await?;
        Ok((target, credential))
    }

    async fn run_stream(
        self,
        call_id: Uuid,
        stream: super::AnthropicStream,
        sender: mpsc::Sender<Result<MessageEvent, LlmError>>,
        permit: OwnedSemaphorePermit,
        started: Instant,
    ) {
        let _permit = permit;
        let mut stream = stream;
        let mut usage = TokenUsage::default();
        let mut first_byte_at = None;
        let mut ttft_ms = None;
        let mut stopped = false;
        let mut failure = None;
        let mut client_disconnected = false;
        let execution = async {
            loop {
                let next = tokio::select! {
                    () = sender.closed() => {
                        client_disconnected = true;
                        failure = Some(LlmError::UpstreamUnavailable);
                        break;
                    }
                    next = tokio::time::timeout(self.timeouts.idle, stream.next()) => {
                        match next {
                            Ok(next) => next,
                            Err(_) => {
                                failure = Some(LlmError::UpstreamTimeout);
                                break;
                            }
                        }
                    }
                };
                match next {
                    Some(Ok(item)) => {
                        if first_byte_at.is_none() {
                            first_byte_at = Some(OffsetDateTime::now_utc());
                        }
                        let event = item.event;
                        match &event {
                            MessageEvent::MessageStart { usage: new, .. }
                            | MessageEvent::MessageDelta { usage: new, .. } => usage.merge(*new),
                            _ => {}
                        }
                        if ttft_ms.is_none() && block_delta_has_output(&event) {
                            ttft_ms = Some(duration_ms(started.elapsed()));
                        }
                        if matches!(event, MessageEvent::MessageStop) {
                            stopped = true;
                            break;
                        }
                        if sender.send(Ok(event)).await.is_err() {
                            client_disconnected = true;
                            failure = Some(LlmError::UpstreamUnavailable);
                            break;
                        }
                    }
                    Some(Err(error)) => {
                        failure = Some(map_provider_error(error));
                        break;
                    }
                    None => {
                        failure = Some(LlmError::InvalidUpstreamResponse);
                        break;
                    }
                }
            }
        };
        if tokio::time::timeout(self.timeouts.total, execution)
            .await
            .is_err()
        {
            failure = Some(LlmError::UpstreamTimeout);
        }
        drop(stream);

        let status = if stopped && failure.is_none() {
            MessageTerminalStatus::Succeeded
        } else if client_disconnected || first_byte_at.is_some() {
            MessageTerminalStatus::Incomplete
        } else {
            MessageTerminalStatus::Unknown
        };
        let error_code = failure.as_ref().map(|error| error.as_str());
        let finish_result = self
            .finish(
                call_id,
                status,
                error_code,
                usage,
                FinishTiming {
                    first_byte_at,
                    started,
                    ttft_ms,
                },
            )
            .await;
        if let Err(error) = finish_result {
            let _ = tokio::time::timeout(self.timeouts.idle, sender.send(Err(error))).await;
        } else if stopped && failure.is_none() {
            let _ = tokio::time::timeout(
                self.timeouts.idle,
                sender.send(Ok(MessageEvent::MessageStop)),
            )
            .await;
        } else if !client_disconnected {
            let _ = tokio::time::timeout(
                self.timeouts.idle,
                sender.send(Err(failure.unwrap_or(LlmError::InvalidUpstreamResponse))),
            )
            .await;
        }
    }

    async fn finish(
        &self,
        call_id: Uuid,
        status: MessageTerminalStatus,
        error_code: Option<&'static str>,
        usage: TokenUsage,
        timing: FinishTiming,
    ) -> Result<(), LlmError> {
        let ended_at = OffsetDateTime::now_utc();
        let elapsed = timing.started.elapsed();
        self.store
            .finish_message(FinishMessage {
                call_id,
                status,
                error_code,
                usage,
                first_byte_at: timing.first_byte_at,
                ended_at,
                ttft_ms: timing.ttft_ms,
                duration_ms: Some(duration_ms(elapsed)),
            })
            .await
    }
}

fn validate_command(command: &MessageCommand, model: ModelTarget) -> Result<(), LlmError> {
    if command.request_bytes > model.max_request_bytes as usize {
        return Err(LlmError::RequestBodyTooLarge);
    }
    if command.logical_model.is_empty()
        || command.messages.is_empty()
        || command.max_tokens == 0
        || command.max_tokens >= model.max_context_tokens
        || command.messages.iter().any(|message| {
            message.content.is_empty()
                || (message.role == MessageRole::Assistant
                    && message
                        .content
                        .iter()
                        .any(|block| matches!(block, ContentBlock::Image { .. })))
                || (message.role == MessageRole::User
                    && message.content.iter().any(|block| {
                        matches!(
                            block,
                            ContentBlock::Thinking { .. }
                                | ContentBlock::RedactedThinking { .. }
                                | ContentBlock::ToolUse { .. }
                        )
                    }))
                || message.content.iter().any(|block| match block {
                    ContentBlock::Text { text } => text.is_empty(),
                    ContentBlock::Thinking { signature, .. } => signature.is_empty(),
                    ContentBlock::RedactedThinking { data } => data.is_empty(),
                    ContentBlock::Image { data, .. } => !is_valid_base64_image(data),
                    ContentBlock::ToolUse { id, name, input } => {
                        id.is_empty()
                            || name.is_empty()
                            || !input.is_object()
                            || id.chars().any(char::is_control)
                            || name.chars().any(char::is_control)
                    }
                    ContentBlock::ToolResult {
                        tool_use_id,
                        content: _,
                        is_error: _,
                    } => tool_use_id.is_empty() || tool_use_id.chars().any(char::is_control),
                })
        })
        || command.system.as_ref().is_some_and(String::is_empty)
        || command.thinking.is_some_and(|thinking| match thinking {
            ThinkingConfig::Disabled => false,
            ThinkingConfig::Enabled { budget_tokens, .. } => {
                budget_tokens < 1024 || budget_tokens >= command.max_tokens
            }
        })
        || command.tools.len() > MAX_TOOLS
        || command.tools.iter().any(|tool| {
            tool.name.is_empty()
                || tool.name.chars().any(char::is_control)
                || !tool.input_schema.is_object()
        })
    {
        return Err(LlmError::InvalidRequest);
    }
    Ok(())
}

const MAX_TOOLS: usize = 128;

fn required_input_modalities(command: &MessageCommand) -> BTreeSet<InputModality> {
    let mut modalities = BTreeSet::new();
    if command.system.is_some() || !command.tools.is_empty() {
        modalities.insert(InputModality::Text);
    }
    for message in &command.messages {
        for block in &message.content {
            modalities.insert(match block {
                ContentBlock::Image { .. } => InputModality::Image,
                ContentBlock::Text { .. }
                | ContentBlock::Thinking { .. }
                | ContentBlock::RedactedThinking { .. }
                | ContentBlock::ToolUse { .. }
                | ContentBlock::ToolResult { .. } => InputModality::Text,
            });
        }
    }
    modalities
}

fn block_delta_has_output(event: &MessageEvent) -> bool {
    matches!(
        event,
        MessageEvent::ContentBlockDelta {
            delta: BlockDelta::Text { text },
            ..
        } if !text.is_empty()
    ) || matches!(
        event,
        MessageEvent::ContentBlockDelta {
            delta: BlockDelta::Thinking { thinking },
            ..
        } if !thinking.is_empty()
    ) || matches!(
        event,
        MessageEvent::ContentBlockDelta {
            delta: BlockDelta::InputJson { partial_json },
            ..
        } if !partial_json.is_empty()
    )
}

fn map_snapshot_error(error: SnapshotUseError) -> LlmError {
    match error {
        SnapshotUseError::Unavailable | SnapshotUseError::Stale => LlmError::SnapshotUnavailable,
        SnapshotUseError::NoRoute => LlmError::RouteUnavailable,
    }
}

fn map_provider_error(error: ProviderError) -> LlmError {
    match error.kind {
        ProviderErrorKind::Unauthorized => LlmError::UpstreamUnauthorized,
        ProviderErrorKind::RateLimited => LlmError::UpstreamRateLimited,
        ProviderErrorKind::Rejected => LlmError::UpstreamRejected,
        ProviderErrorKind::Timeout => LlmError::UpstreamTimeout,
        ProviderErrorKind::Unavailable => LlmError::UpstreamUnavailable,
        ProviderErrorKind::InvalidResponse => LlmError::InvalidUpstreamResponse,
    }
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeSet,
        future::pending,
        sync::{
            Mutex,
            atomic::{AtomicBool, AtomicUsize},
        },
    };

    use async_trait::async_trait;
    use tokio::sync::Notify;

    use super::*;
    use crate::{
        application::{
            asset::{
                AssetApplicationError, AssetSnapshotStore, ChannelApiKey, ChannelTargetError,
                ChannelTargetValidator,
            },
            llm::{
                AnthropicStream, AnthropicStreamItem, BlockStart, DataPlaneAuthMethod,
                ImageMediaType, InputMessage, MessageRole, ResolvedMessageCredential,
                ResponseBlock,
            },
        },
        domain::{
            asset::{
                AssetDefinition, AssetKind, ChannelDefinition, ChannelModelDefinition,
                InputModality, ModelDefinition, ProviderBaseUrl, ProviderDefinition,
                ProviderModelDefinition, ProviderProtocol, RouteCandidate, RouteDefinition,
            },
            identity::{User, UserStatus},
            pricing::{Currency, ModelPricing},
            snapshot::{McpSnapshotData, RouteSelectionKind, SnapshotAsset, SnapshotData},
        },
    };

    struct FakeSnapshotStore(SnapshotData);

    #[async_trait]
    impl AssetSnapshotStore for FakeSnapshotStore {
        async fn load_snapshot(&self) -> Result<SnapshotData, AssetApplicationError> {
            Ok(self.0.clone())
        }
    }

    struct AllowTargets;

    #[async_trait]
    impl ChannelTargetValidator for AllowTargets {
        async fn validate(&self, _: &ProviderBaseUrl) -> Result<(), ChannelTargetError> {
            Ok(())
        }
    }

    struct FakeMessageStore {
        call_id: Uuid,
        begin_error: Option<LlmError>,
        authorized_group_ids: Mutex<BTreeSet<Uuid>>,
        begins: Mutex<Vec<BeginMessage>>,
        targets: Mutex<Vec<MessageTarget>>,
        finishes: Mutex<Vec<FinishMessage>>,
        finished: AtomicBool,
        finish_notification: Notify,
    }

    impl FakeMessageStore {
        fn new(begin_error: Option<LlmError>) -> Self {
            Self {
                call_id: Uuid::new_v4(),
                begin_error,
                authorized_group_ids: Mutex::new(BTreeSet::new()),
                begins: Mutex::new(Vec::new()),
                targets: Mutex::new(Vec::new()),
                finishes: Mutex::new(Vec::new()),
                finished: AtomicBool::new(false),
                finish_notification: Notify::new(),
            }
        }
    }

    #[async_trait]
    impl MessageStore for FakeMessageStore {
        async fn begin_message(&self, begin: BeginMessage) -> Result<BegunMessage, LlmError> {
            let current_group_ids = self.authorized_group_ids.lock().expect("authorized groups");
            let authorized_group_ids = match begin.api_key_route_group_id {
                Some(group_id) if !current_group_ids.contains(&group_id) => {
                    return Err(LlmError::Forbidden);
                }
                Some(group_id) => BTreeSet::from([group_id]),
                None => current_group_ids.clone(),
            };
            drop(current_group_ids);
            self.begins.lock().expect("begins").push(begin);
            if let Some(error) = self.begin_error {
                return Err(error);
            }
            Ok(BegunMessage {
                call_id: self.call_id,
                authorized_group_ids,
            })
        }

        async fn attach_message_target(&self, target: MessageTarget) -> Result<(), LlmError> {
            self.targets.lock().expect("targets").push(target);
            Ok(())
        }

        async fn finish_message(&self, finish: FinishMessage) -> Result<(), LlmError> {
            self.finishes.lock().expect("finishes").push(finish);
            self.finished.store(true, Ordering::Release);
            self.finish_notification.notify_one();
            Ok(())
        }
    }

    struct FakeCredentials {
        calls: AtomicUsize,
        error: Option<LlmError>,
    }

    #[async_trait]
    impl MessageCredentialResolver for FakeCredentials {
        async fn resolve_message(
            &self,
            _: &RouteSelection,
        ) -> Result<ResolvedMessageCredential, LlmError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(error) = self.error {
                return Err(error);
            }
            Ok(ResolvedMessageCredential {
                credential_id: Uuid::new_v4(),
                api_key: ChannelApiKey::new("test-key".to_owned()),
            })
        }
    }

    enum ProviderReply {
        Complete(MessageResult),
        Stream(AnthropicStream),
        Error(ProviderError),
    }

    struct FakeProvider {
        reply: Mutex<Option<ProviderReply>>,
        calls: AtomicUsize,
        models: Mutex<Vec<(String, String)>>,
        messages: Mutex<Vec<Vec<InputMessage>>>,
        thinking: Mutex<Vec<Option<ThinkingConfig>>>,
    }

    impl FakeProvider {
        fn new(reply: ProviderReply) -> Self {
            Self {
                reply: Mutex::new(Some(reply)),
                calls: AtomicUsize::new(0),
                models: Mutex::new(Vec::new()),
                messages: Mutex::new(Vec::new()),
                thinking: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl AnthropicProvider for FakeProvider {
        async fn execute(
            &self,
            request: AnthropicRequest<'_>,
        ) -> Result<AnthropicResponse, ProviderError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(request.credential.as_str(), "test-key");
            self.models.lock().expect("models").push((
                request.target.upstream_model.clone(),
                request.logical_model.to_owned(),
            ));
            self.messages
                .lock()
                .expect("messages")
                .push(request.messages.to_vec());
            self.thinking
                .lock()
                .expect("thinking")
                .push(request.thinking);
            match self
                .reply
                .lock()
                .expect("provider reply")
                .take()
                .expect("exactly one provider call")
            {
                ProviderReply::Complete(result) => Ok(AnthropicResponse::Complete(result)),
                ProviderReply::Stream(stream) => Ok(AnthropicResponse::Stream(stream)),
                ProviderReply::Error(error) => Err(error),
            }
        }
    }

    struct Fixture {
        service: MessagesService,
        store: Arc<FakeMessageStore>,
        credentials: Arc<FakeCredentials>,
        provider: Arc<FakeProvider>,
    }

    impl Fixture {
        async fn invoke(&self, stream: bool) -> Result<MessageInvocation, LlmError> {
            self.service
                .invoke(principal(), "request-test".to_owned(), command(stream))
                .await
        }
    }

    async fn fixture(
        data: SnapshotData,
        begin_error: Option<LlmError>,
        credential_error: Option<LlmError>,
        reply: ProviderReply,
    ) -> Fixture {
        let snapshot = Arc::new(AssetSnapshotService::new(
            Arc::new(FakeSnapshotStore(data)),
            Arc::new(AllowTargets),
            Duration::from_secs(60),
        ));
        snapshot.refresh().await.expect("valid test snapshot");
        let store = Arc::new(FakeMessageStore::new(begin_error));
        let credentials = Arc::new(FakeCredentials {
            calls: AtomicUsize::new(0),
            error: credential_error,
        });
        let provider = Arc::new(FakeProvider::new(reply));
        let service = MessagesService::new(
            snapshot,
            store.clone(),
            credentials.clone(),
            provider.clone(),
            4,
            MessagesTimeouts {
                idle: Duration::from_secs(5),
                total: Duration::from_secs(5),
            },
        );
        Fixture {
            service,
            store,
            credentials,
            provider,
        }
    }

    async fn routed_fixture(reply: ProviderReply) -> Fixture {
        fixture(snapshot_data(true), None, None, reply).await
    }

    fn snapshot_data(with_route: bool) -> SnapshotData {
        snapshot_data_with_modalities(with_route, BTreeSet::from([InputModality::Text]))
    }

    fn snapshot_data_with_group_route(group_id: Uuid) -> (SnapshotData, Uuid) {
        let mut data = snapshot_data(true);
        let mut route = data
            .assets
            .iter()
            .find(|asset| asset.kind == AssetKind::Route)
            .expect("default route")
            .clone();
        route.id = Uuid::new_v4();
        route.name = "group-route".to_owned();
        let AssetDefinition::Route(definition) = &mut route.definition else {
            unreachable!()
        };
        definition.group_id = Some(group_id);
        definition.priority = Some(10);
        let route_id = route.id;
        data.assets.push(route);
        (data, route_id)
    }

    fn snapshot_data_with_modalities(
        with_route: bool,
        input_modalities: BTreeSet<InputModality>,
    ) -> SnapshotData {
        let model_id = Uuid::new_v4();
        let provider_id = Uuid::new_v4();
        let provider_model_id = Uuid::new_v4();
        let channel_id = Uuid::new_v4();
        let channel_model_id = Uuid::new_v4();
        let mut assets = vec![
            asset(
                model_id,
                AssetKind::Model,
                "chat-default",
                AssetDefinition::Model(ModelDefinition {
                    display_name: None,
                    max_context_tokens: 32_000,
                    max_request_bytes: 4096,
                    pricing: ModelPricing {
                        currency: Currency::Cny,
                        input: 2_000_000,
                        output: 8_000_000,
                        cache_creation_input: 2_500_000,
                        cache_read_input: 200_000,
                    },
                }),
            ),
            asset(
                provider_id,
                AssetKind::Provider,
                "provider",
                AssetDefinition::Provider(ProviderDefinition {
                    display_name: None,
                    protocol: ProviderProtocol::AnthropicMessages,
                    base_url: ProviderBaseUrl::parse("https://provider.example.com")
                        .expect("valid test URL"),
                    models: vec![ProviderModelDefinition {
                        provider_model_id,
                        upstream_model: "upstream-chat".to_owned(),
                        display_name: None,
                        max_context_tokens: 32_000,
                        max_output_tokens: 8_000,
                        input_modalities,
                        reasoning: None,
                        position: 0,
                    }],
                }),
            ),
            asset(
                channel_id,
                AssetKind::Channel,
                "channel",
                AssetDefinition::Channel(ChannelDefinition {
                    provider_id,
                    account_label: None,
                    plan_label: None,
                    models: vec![ChannelModelDefinition {
                        channel_model_id,
                        provider_model_id,
                        upstream_model: "upstream-chat".to_owned(),
                        disabled: false,
                        position: 0,
                    }],
                }),
            ),
        ];
        if with_route {
            assets.push(asset(
                Uuid::new_v4(),
                AssetKind::Route,
                "route",
                AssetDefinition::Route(RouteDefinition {
                    model_id,
                    group_id: None,
                    priority: None,
                    candidates: vec![RouteCandidate {
                        channel_id,
                        channel_model_id: Some(channel_model_id),
                        weight: 1,
                    }],
                }),
            ));
        }
        SnapshotData {
            tenants: Vec::new(),
            revision: 7,
            assets,
            mcp: McpSnapshotData::default(),
        }
    }

    fn asset(id: Uuid, kind: AssetKind, name: &str, definition: AssetDefinition) -> SnapshotAsset {
        SnapshotAsset {
            id,
            tenant: "default".to_owned(),
            kind,
            name: name.to_owned(),
            disabled: false,
            definition,
        }
    }

    fn principal() -> DataPlanePrincipal {
        DataPlanePrincipal {
            user: User {
                id: Uuid::new_v4(),
                issuer: "https://identity.example.com".to_owned(),
                subject: "subject".to_owned(),
                email: None,
                display_name: "Test User".to_owned(),
                source: "oidc".to_owned(),
                tenant: "default".to_owned(),
                status: UserStatus::Active,
                roles: BTreeSet::new(),
                group_ids: Vec::new(),
                groups: Vec::new(),
                last_login_at: None,
                session_count: 0,
            },
            method: DataPlaneAuthMethod::Oidc,
            api_key_id: None,
            api_key_route_group_id: None,
        }
    }

    fn command(stream: bool) -> MessageCommand {
        MessageCommand {
            logical_model: "chat-default".to_owned(),
            messages: vec![InputMessage {
                role: MessageRole::User,
                content: vec![ContentBlock::Text {
                    text: "hello".to_owned(),
                }],
            }],
            system: None,
            tools: Vec::new(),
            thinking: None,
            max_tokens: 32,
            stream,
            request_bytes: 64,
        }
    }

    fn image_command() -> MessageCommand {
        let mut command = command(false);
        command.messages[0].content = vec![
            ContentBlock::Image {
                media_type: ImageMediaType::Png,
                data: "AA==".to_owned(),
            },
            ContentBlock::Text {
                text: "describe this image".to_owned(),
            },
        ];
        command
    }

    fn complete_reply() -> ProviderReply {
        ProviderReply::Complete(MessageResult {
            id: "message-1".to_owned(),
            logical_model: "upstream-chat".to_owned(),
            content: vec![ResponseBlock::Text {
                text: "done".to_owned(),
            }],
            stop_reason: Some("end_turn".to_owned()),
            stop_sequence: None,
            usage: TokenUsage {
                input: Some(10),
                output: Some(4),
                cache_creation_input: Some(2),
                cache_read_input: Some(1),
            },
        })
    }

    #[tokio::test]
    async fn authorized_and_api_key_groups_persist_route_attribution() {
        let group_id = Uuid::new_v4();
        for (api_key_bound, expected_selection) in [
            (false, RouteSelectionKind::GroupPriority),
            (true, RouteSelectionKind::ApiKeyGroup),
        ] {
            let (data, group_route_id) = snapshot_data_with_group_route(group_id);
            let fixture = fixture(data, None, None, complete_reply()).await;
            fixture
                .store
                .authorized_group_ids
                .lock()
                .expect("authorized groups")
                .insert(group_id);
            let mut principal = principal();
            if api_key_bound {
                principal.method = DataPlaneAuthMethod::ApiKey;
                principal.api_key_id = Some(Uuid::new_v4());
                principal.api_key_route_group_id = Some(group_id);
            }
            let invocation = fixture
                .service
                .invoke(principal, "request-group".to_owned(), command(false))
                .await
                .expect("group-routed invocation");
            assert!(matches!(invocation, MessageInvocation::Complete(_)));
            let targets = fixture.store.targets.lock().expect("targets");
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0].route_id, group_route_id);
            assert_eq!(targets[0].matched_group_id, Some(group_id));
            assert_eq!(targets[0].route_priority, Some(10));
            assert_eq!(targets[0].route_selection, expected_selection);
        }
    }

    fn stream_reply(events: Vec<MessageEvent>) -> ProviderReply {
        let items = events
            .into_iter()
            .map(|event| Ok(AnthropicStreamItem { event }))
            .collect::<Vec<Result<_, ProviderError>>>();
        ProviderReply::Stream(Box::pin(futures_util::stream::iter(items)))
    }

    fn message_start(usage: TokenUsage) -> MessageEvent {
        MessageEvent::MessageStart {
            id: "message-1".to_owned(),
            usage,
        }
    }

    async fn wait_for(notification: &Notify) {
        tokio::time::timeout(Duration::from_secs(1), notification.notified())
            .await
            .expect("notification before timeout");
    }

    #[tokio::test]
    async fn authorization_and_quota_begin_failures_do_not_resolve_or_call_or_finish() {
        for error in [LlmError::Forbidden, LlmError::QuotaExceeded] {
            let fixture = fixture(snapshot_data(true), Some(error), None, complete_reply()).await;
            assert_eq!(fixture.invoke(false).await.err(), Some(error));
            assert_eq!(fixture.credentials.calls.load(Ordering::SeqCst), 0);
            assert_eq!(fixture.provider.calls.load(Ordering::SeqCst), 0);
            assert!(fixture.store.finishes.lock().expect("finishes").is_empty());
        }
    }

    #[tokio::test]
    async fn complete_success_uses_the_upstream_target_and_persists_logical_model_usage() {
        let fixture = routed_fixture(complete_reply()).await;
        let MessageInvocation::Complete(result) =
            fixture.invoke(false).await.expect("complete invocation")
        else {
            panic!("expected non-streaming result");
        };
        assert_eq!(result.logical_model, "chat-default");
        assert_eq!(
            result.content,
            vec![ResponseBlock::Text {
                text: "done".to_owned()
            }]
        );
        assert_eq!(
            fixture.provider.models.lock().expect("models").as_slice(),
            &[("upstream-chat".to_owned(), "chat-default".to_owned())]
        );
        let begins = fixture.store.begins.lock().expect("begins");
        assert_eq!(begins.len(), 1);
        assert_eq!(begins[0].max_tokens, 32);
        assert_eq!(begins[0].reserved_micros, 416);
        assert_eq!(begins[0].pricing.currency, Currency::Cny);
        drop(begins);
        assert_eq!(fixture.store.targets.lock().expect("targets").len(), 1);
        let finishes = fixture.store.finishes.lock().expect("finishes");
        assert_eq!(finishes.len(), 1);
        assert_eq!(finishes[0].status, MessageTerminalStatus::Succeeded);
        assert_eq!(finishes[0].error_code, None);
        assert_eq!(finishes[0].usage, result.usage);
    }

    #[tokio::test]
    async fn image_requests_use_capable_routes_and_reject_text_only_routes() {
        let fixture = fixture(
            snapshot_data_with_modalities(
                true,
                BTreeSet::from([InputModality::Text, InputModality::Image]),
            ),
            None,
            None,
            complete_reply(),
        )
        .await;
        let invocation = fixture
            .service
            .invoke(principal(), "request-image".to_owned(), image_command())
            .await
            .expect("image-capable invocation");
        assert!(matches!(invocation, MessageInvocation::Complete(_)));
        assert_eq!(fixture.provider.calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            fixture.provider.messages.lock().expect("messages")[0][0].content,
            image_command().messages[0].content
        );

        let fixture = routed_fixture(complete_reply()).await;
        assert_eq!(
            fixture
                .service
                .invoke(principal(), "request-image".to_owned(), image_command())
                .await
                .err(),
            Some(LlmError::UnsupportedInputModality)
        );
        assert_eq!(fixture.provider.calls.load(Ordering::SeqCst), 0);
        let finishes = fixture.store.finishes.lock().expect("finishes");
        assert_eq!(finishes.len(), 1);
        assert_eq!(finishes[0].status, MessageTerminalStatus::Failed);
        assert_eq!(finishes[0].error_code, Some("unsupported_input_modality"));
    }

    #[tokio::test]
    async fn openai_compatible_channel_reaches_the_provider_port() {
        let mut data = snapshot_data(true);
        for asset in &mut data.assets {
            if let AssetDefinition::Provider(provider) = &mut asset.definition {
                provider.protocol = ProviderProtocol::OpenAiCompatible;
            }
        }
        let fixture = fixture(data, None, None, complete_reply()).await;
        let invocation = fixture
            .invoke(false)
            .await
            .expect("openai-compatible route invocation");
        assert!(matches!(invocation, MessageInvocation::Complete(_)));
        assert_eq!(fixture.provider.calls.load(Ordering::SeqCst), 1);
        assert_eq!(fixture.store.targets.lock().expect("targets").len(), 1);
    }

    #[tokio::test]
    async fn enabled_thinking_reaches_anthropic_and_is_rejected_for_openai() {
        let enabled = ThinkingConfig::Enabled {
            budget_tokens: 1024,
            display: crate::application::llm::ThinkingDisplay::Summarized,
        };
        let mut high = command(false);
        high.max_tokens = 2048;
        high.thinking = Some(enabled);

        let anthropic = routed_fixture(complete_reply()).await;
        anthropic
            .service
            .invoke(principal(), "request-thinking".to_owned(), high.clone())
            .await
            .expect("Anthropic extended thinking");
        assert_eq!(
            anthropic
                .provider
                .thinking
                .lock()
                .expect("thinking")
                .as_slice(),
            &[Some(enabled)]
        );

        let mut data = snapshot_data(true);
        for asset in &mut data.assets {
            if let AssetDefinition::Provider(provider) = &mut asset.definition {
                provider.protocol = ProviderProtocol::OpenAiCompatible;
            }
        }
        let openai = fixture(data, None, None, complete_reply()).await;
        assert_eq!(
            openai
                .service
                .invoke(principal(), "request-thinking".to_owned(), high)
                .await
                .err(),
            Some(LlmError::UnsupportedThinking)
        );
        assert_eq!(openai.credentials.calls.load(Ordering::SeqCst), 0);
        assert_eq!(openai.provider.calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            openai.store.finishes.lock().expect("finishes")[0].error_code,
            Some("unsupported_thinking")
        );

        let mut history = command(false);
        history.messages.push(InputMessage {
            role: MessageRole::Assistant,
            content: vec![ContentBlock::Thinking {
                thinking: "reasoning".to_owned(),
                signature: "signed".to_owned(),
            }],
        });
        assert_eq!(
            openai
                .service
                .invoke(principal(), "request-thinking-history".to_owned(), history)
                .await
                .err(),
            Some(LlmError::UnsupportedThinking)
        );
        assert_eq!(openai.provider.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn invalid_thinking_budget_is_rejected_before_reservation() {
        let fixture = routed_fixture(complete_reply()).await;
        for budget_tokens in [0, 1023, 2048] {
            let mut invalid = command(false);
            invalid.max_tokens = 2048;
            invalid.thinking = Some(ThinkingConfig::Enabled {
                budget_tokens,
                display: crate::application::llm::ThinkingDisplay::Summarized,
            });
            assert_eq!(
                fixture
                    .service
                    .invoke(principal(), "request-thinking".to_owned(), invalid)
                    .await
                    .err(),
                Some(LlmError::InvalidRequest)
            );
        }
        assert!(fixture.store.begins.lock().expect("begins").is_empty());
        assert_eq!(fixture.provider.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn invalid_base64_image_data_is_rejected_before_reservation() {
        let fixture = fixture(
            snapshot_data_with_modalities(
                true,
                BTreeSet::from([InputModality::Text, InputModality::Image]),
            ),
            None,
            None,
            complete_reply(),
        )
        .await;
        let mut invalid_data = image_command();
        invalid_data.messages[0].content[0] = ContentBlock::Image {
            media_type: ImageMediaType::Png,
            data: "not base64".to_owned(),
        };
        let mut assistant_image = image_command();
        assistant_image.messages[0].role = MessageRole::Assistant;
        for command in [invalid_data, assistant_image] {
            assert_eq!(
                fixture
                    .service
                    .invoke(principal(), "request-image".to_owned(), command)
                    .await
                    .err(),
                Some(LlmError::InvalidRequest)
            );
        }
        assert!(fixture.store.begins.lock().expect("begins").is_empty());
        assert_eq!(fixture.provider.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn image_only_commands_require_only_the_image_modality() {
        let mut command = image_command();
        command.messages[0].content.truncate(1);
        assert_eq!(
            required_input_modalities(&command),
            BTreeSet::from([InputModality::Image])
        );
    }

    #[test]
    fn thinking_delta_counts_as_stream_output_for_ttft() {
        assert!(block_delta_has_output(&MessageEvent::ContentBlockDelta {
            index: 0,
            delta: BlockDelta::Thinking {
                thinking: "reasoning".to_owned(),
            },
        }));
    }

    #[tokio::test]
    async fn model_request_byte_limit_fails_before_reservation_or_upstream_call() {
        let fixture = routed_fixture(complete_reply()).await;
        let mut oversized = command(false);
        oversized.request_bytes = 4097;

        assert_eq!(
            fixture
                .service
                .invoke(principal(), "request-too-large".to_owned(), oversized)
                .await
                .err(),
            Some(LlmError::RequestBodyTooLarge)
        );
        assert!(fixture.store.begins.lock().expect("begins").is_empty());
        assert_eq!(fixture.credentials.calls.load(Ordering::SeqCst), 0);
        assert_eq!(fixture.provider.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn prepare_failures_finish_failed_and_after_send_timeout_is_unknown_without_retry() {
        for (with_route, credential_error, expected, credential_calls) in [
            (false, None, LlmError::RouteUnavailable, 0),
            (
                true,
                Some(LlmError::CredentialUnavailable),
                LlmError::CredentialUnavailable,
                1,
            ),
        ] {
            let fixture = fixture(
                snapshot_data(with_route),
                None,
                credential_error,
                complete_reply(),
            )
            .await;
            assert_eq!(fixture.invoke(false).await.err(), Some(expected));
            assert_eq!(
                fixture.credentials.calls.load(Ordering::SeqCst),
                credential_calls
            );
            assert_eq!(fixture.provider.calls.load(Ordering::SeqCst), 0);
            let finishes = fixture.store.finishes.lock().expect("finishes");
            assert_eq!(finishes.len(), 1);
            assert_eq!(finishes[0].status, MessageTerminalStatus::Failed);
            assert_eq!(finishes[0].error_code, Some(expected.as_str()));
            assert_eq!(finishes[0].usage, TokenUsage::default());
        }

        let fixture = routed_fixture(ProviderReply::Error(ProviderError::after_send(
            ProviderErrorKind::Timeout,
        )))
        .await;
        assert_eq!(
            fixture.invoke(false).await.err(),
            Some(LlmError::UpstreamTimeout)
        );
        assert_eq!(fixture.provider.calls.load(Ordering::SeqCst), 1);
        let finishes = fixture.store.finishes.lock().expect("finishes");
        assert_eq!(finishes.len(), 1);
        assert_eq!(finishes[0].status, MessageTerminalStatus::Unknown);
        assert_eq!(finishes[0].error_code, Some("upstream_timeout"));
    }

    #[tokio::test]
    async fn stream_forwards_bounded_events_merges_usage_and_stops_after_successful_finish() {
        let initial = TokenUsage {
            input: Some(10),
            output: None,
            cache_creation_input: Some(2),
            cache_read_input: None,
        };
        let delta = TokenUsage {
            input: Some(11),
            output: Some(7),
            cache_creation_input: None,
            cache_read_input: Some(3),
        };
        let fixture = routed_fixture(stream_reply(vec![
            message_start(initial),
            MessageEvent::ContentBlockStart {
                index: 0,
                start: BlockStart::Text,
            },
            MessageEvent::ContentBlockDelta {
                index: 0,
                delta: BlockDelta::Text {
                    text: "hello".to_owned(),
                },
            },
            MessageEvent::MessageDelta {
                stop_reason: Some("end_turn".to_owned()),
                stop_sequence: None,
                usage: delta,
            },
            MessageEvent::MessageStop,
        ]))
        .await;
        let MessageInvocation::Stream {
            logical_model,
            mut events,
        } = fixture.invoke(true).await.expect("stream invocation")
        else {
            panic!("expected streaming result");
        };
        assert_eq!(logical_model, "chat-default");
        assert_eq!(events.max_capacity(), STREAM_QUEUE_EVENTS);

        let mut forwarded = Vec::new();
        let mut stop_after_finish = false;
        while let Some(item) = events.recv().await {
            if matches!(item, Ok(MessageEvent::MessageStop)) {
                stop_after_finish = fixture.store.finished.load(Ordering::Acquire);
            }
            forwarded.push(item);
        }
        assert!(stop_after_finish);
        assert_eq!(forwarded.len(), 5);
        assert!(matches!(
            &forwarded[0],
            Ok(MessageEvent::MessageStart { usage, .. }) if *usage == initial
        ));
        assert!(matches!(
            &forwarded[1],
            Ok(MessageEvent::ContentBlockStart {
                index: 0,
                start: BlockStart::Text
            })
        ));
        assert!(matches!(
            &forwarded[2],
            Ok(MessageEvent::ContentBlockDelta {
                delta: BlockDelta::Text { text },
                ..
            }) if text == "hello"
        ));
        assert!(matches!(
            &forwarded[3],
            Ok(MessageEvent::MessageDelta { usage, .. }) if *usage == delta
        ));
        assert!(matches!(&forwarded[4], Ok(MessageEvent::MessageStop)));

        let finishes = fixture.store.finishes.lock().expect("finishes");
        assert_eq!(finishes.len(), 1);
        assert_eq!(finishes[0].status, MessageTerminalStatus::Succeeded);
        assert_eq!(
            finishes[0].usage,
            TokenUsage {
                input: Some(11),
                output: Some(7),
                cache_creation_input: Some(2),
                cache_read_input: Some(3),
            }
        );
        assert!(finishes[0].first_byte_at.is_some());
        assert!(finishes[0].ttft_ms.is_some());
    }

    struct NotifyOnDrop(Arc<Notify>);

    impl Drop for NotifyOnDrop {
        fn drop(&mut self) {
            self.0.notify_one();
        }
    }

    #[tokio::test]
    async fn dropping_receiver_cancels_pending_upstream_and_finishes_incomplete_with_usage() {
        let entered = Arc::new(Notify::new());
        let dropped = Arc::new(Notify::new());
        let usage = TokenUsage {
            input: Some(10),
            output: Some(2),
            cache_creation_input: None,
            cache_read_input: Some(1),
        };
        let stream = {
            let entered = entered.clone();
            let dropped = dropped.clone();
            async_stream::stream! {
                let _on_drop = NotifyOnDrop(dropped);
                yield Ok(AnthropicStreamItem {
                    event: message_start(usage),
                });
                entered.notify_one();
                pending::<()>().await;
            }
        };
        let fixture = routed_fixture(ProviderReply::Stream(Box::pin(stream))).await;
        let MessageInvocation::Stream { mut events, .. } =
            fixture.invoke(true).await.expect("stream invocation")
        else {
            panic!("expected streaming result");
        };
        assert!(matches!(
            events.recv().await,
            Some(Ok(MessageEvent::MessageStart { .. }))
        ));
        wait_for(&entered).await;
        drop(events);
        wait_for(&dropped).await;
        wait_for(&fixture.store.finish_notification).await;

        let finishes = fixture.store.finishes.lock().expect("finishes");
        assert_eq!(finishes.len(), 1);
        assert_eq!(finishes[0].status, MessageTerminalStatus::Incomplete);
        assert_eq!(finishes[0].error_code, Some("upstream_unavailable"));
        assert_eq!(finishes[0].usage, usage);
        assert!(finishes[0].first_byte_at.is_some());
    }

    #[tokio::test]
    async fn upstream_eof_without_message_stop_finishes_by_progress_and_returns_controlled_error() {
        for (has_output, expected_status) in [
            (false, MessageTerminalStatus::Unknown),
            (true, MessageTerminalStatus::Incomplete),
        ] {
            let usage = TokenUsage {
                input: Some(9),
                output: None,
                cache_creation_input: None,
                cache_read_input: None,
            };
            let upstream = if has_output {
                vec![message_start(usage)]
            } else {
                Vec::new()
            };
            let fixture = routed_fixture(stream_reply(upstream)).await;
            let MessageInvocation::Stream { mut events, .. } =
                fixture.invoke(true).await.expect("stream invocation")
            else {
                panic!("expected streaming result");
            };
            let mut received = Vec::new();
            while let Some(item) = events.recv().await {
                received.push(item);
            }
            assert_eq!(received.len(), if has_output { 2 } else { 1 });
            if has_output {
                assert!(matches!(
                    &received[0],
                    Ok(MessageEvent::MessageStart { .. })
                ));
            }
            assert!(matches!(
                received.last(),
                Some(Err(LlmError::InvalidUpstreamResponse))
            ));
            let finishes = fixture.store.finishes.lock().expect("finishes");
            assert_eq!(finishes.len(), 1);
            assert_eq!(finishes[0].status, expected_status);
            assert_eq!(finishes[0].error_code, Some("invalid_upstream_response"));
            assert_eq!(
                finishes[0].usage,
                if has_output {
                    usage
                } else {
                    TokenUsage::default()
                }
            );
            assert_eq!(finishes[0].first_byte_at.is_some(), has_output);
        }
    }

    #[test]
    fn missing_usage_falls_back_to_the_reservation_only_after_completion_or_output() {
        let base = FinishMessage {
            call_id: Uuid::nil(),
            status: MessageTerminalStatus::Succeeded,
            error_code: None,
            usage: TokenUsage::default(),
            first_byte_at: None,
            ended_at: OffsetDateTime::UNIX_EPOCH,
            ttft_ms: None,
            duration_ms: None,
        };
        for (status, delivered, expected) in [
            (MessageTerminalStatus::Succeeded, false, true),
            (MessageTerminalStatus::Incomplete, true, true),
            (MessageTerminalStatus::Incomplete, false, false),
            (MessageTerminalStatus::Failed, true, false),
            (MessageTerminalStatus::Unknown, true, false),
        ] {
            let finish = FinishMessage {
                status,
                first_byte_at: delivered.then_some(OffsetDateTime::UNIX_EPOCH),
                ..base.clone()
            };
            assert_eq!(
                finish.charge_reserved_when_usage_missing(),
                expected,
                "{status:?} delivered={delivered}"
            );
        }
    }

    struct TwoTenantModels {
        data: SnapshotData,
        default_model_id: Uuid,
        default_channel_id: Uuid,
        default_route_id: Uuid,
        tenant_b_model_id: Uuid,
        tenant_b_channel_id: Uuid,
        tenant_b_group_route_id: Uuid,
    }

    fn two_tenant_models(tenant_b_group: Uuid) -> TwoTenantModels {
        let mut data = snapshot_data(true);
        let default_model_id = data.assets[0].id;
        let default_channel_id = data.assets[2].id;
        let default_route_id = data.assets[3].id;

        let mut tenant_b = snapshot_data(true);
        for asset in &mut tenant_b.assets {
            asset.tenant = "tenant-b".to_owned();
            if let AssetDefinition::Channel(channel) = &mut asset.definition {
                for model in &mut channel.models {
                    model.upstream_model = "upstream-b".to_owned();
                }
            }
        }
        let tenant_b_model_id = tenant_b.assets[0].id;
        let tenant_b_channel_id = tenant_b.assets[2].id;
        let mut group_route = tenant_b.assets[3].clone();
        group_route.id = Uuid::from_u128(0x7777_0001);
        if let AssetDefinition::Route(route) = &mut group_route.definition {
            route.group_id = Some(tenant_b_group);
            route.priority = Some(10);
        }
        let tenant_b_group_route_id = group_route.id;
        tenant_b.assets.push(group_route);
        data.assets.extend(tenant_b.assets);

        TwoTenantModels {
            data,
            default_model_id,
            default_channel_id,
            default_route_id,
            tenant_b_model_id,
            tenant_b_channel_id,
            tenant_b_group_route_id,
        }
    }

    fn principal_for_tenant(tenant: &str) -> DataPlanePrincipal {
        let mut principal = principal();
        principal.user.tenant = tenant.to_owned();
        principal
    }

    #[tokio::test]
    async fn same_model_name_in_two_tenants_uses_only_callers_model_and_routes() {
        let group_b = Uuid::from_u128(0xbbb1);
        let setup = two_tenant_models(group_b);

        let default_fixture = fixture(setup.data.clone(), None, None, complete_reply()).await;
        default_fixture
            .service
            .invoke(
                principal_for_tenant("default"),
                "req-default".to_owned(),
                command(false),
            )
            .await
            .expect("default tenant invocation");
        {
            let begins = default_fixture.store.begins.lock().expect("begins");
            assert_eq!(begins[0].model_id, setup.default_model_id);
        }
        assert_eq!(
            default_fixture.store.targets.lock().expect("targets")[0].channel_id,
            setup.default_channel_id
        );
        assert_eq!(
            default_fixture
                .provider
                .models
                .lock()
                .expect("models")
                .as_slice(),
            &[("upstream-chat".to_owned(), "chat-default".to_owned())]
        );

        // Tenant B binds its own group route; default's model cannot select it.
        let group_fixture = fixture(setup.data.clone(), None, None, complete_reply()).await;
        group_fixture
            .store
            .authorized_group_ids
            .lock()
            .expect("groups")
            .insert(group_b);
        group_fixture
            .service
            .invoke(
                principal_for_tenant("tenant-b"),
                "req-b".to_owned(),
                command(false),
            )
            .await
            .expect("tenant-b group invocation");
        {
            let begins = group_fixture.store.begins.lock().expect("begins");
            assert_eq!(begins[0].model_id, setup.tenant_b_model_id);
        }
        {
            let targets = group_fixture.store.targets.lock().expect("targets");
            assert_eq!(targets[0].route_id, setup.tenant_b_group_route_id);
            assert_eq!(targets[0].channel_id, setup.tenant_b_channel_id);
            assert_eq!(targets[0].matched_group_id, Some(group_b));
            assert_eq!(
                targets[0].route_selection,
                RouteSelectionKind::GroupPriority
            );
        }
        assert_eq!(
            group_fixture
                .provider
                .models
                .lock()
                .expect("models")
                .as_slice(),
            &[("upstream-b".to_owned(), "chat-default".to_owned())]
        );

        // A default caller holding B's group UUID still cannot hit B's group route.
        let cross_group_fixture = fixture(setup.data, None, None, complete_reply()).await;
        cross_group_fixture
            .store
            .authorized_group_ids
            .lock()
            .expect("groups")
            .insert(group_b);
        cross_group_fixture
            .service
            .invoke(
                principal_for_tenant("default"),
                "req-default-foreign-group".to_owned(),
                command(false),
            )
            .await
            .expect("default route invocation");
        let targets = cross_group_fixture.store.targets.lock().expect("targets");
        assert_eq!(targets[0].route_id, setup.default_route_id);
        assert_eq!(targets[0].channel_id, setup.default_channel_id);
        assert_eq!(targets[0].matched_group_id, None);
        assert_eq!(targets[0].route_selection, RouteSelectionKind::Default);
    }

    #[tokio::test]
    async fn missing_tenant_snapshot_or_model_never_falls_back_to_default() {
        // Tenant B is absent from the snapshot altogether: fails before reservation.
        let absent_tenant = fixture(snapshot_data(true), None, None, complete_reply()).await;
        assert_eq!(
            absent_tenant
                .service
                .invoke(
                    principal_for_tenant("tenant-b"),
                    "req-absent".to_owned(),
                    command(false)
                )
                .await
                .err(),
            Some(LlmError::SnapshotUnavailable)
        );
        assert!(
            absent_tenant
                .store
                .begins
                .lock()
                .expect("begins")
                .is_empty()
        );
        assert_eq!(absent_tenant.credentials.calls.load(Ordering::SeqCst), 0);
        assert_eq!(absent_tenant.provider.calls.load(Ordering::SeqCst), 0);

        // Declared empty tenant with zero assets: materialized partition -> 404 NotFound,
        // not the unknown-tenant snapshot_unavailable error.
        let mut empty_tenant_data = snapshot_data(true);
        empty_tenant_data.tenants.push("tenant-empty".to_owned());
        let empty_tenant = fixture(empty_tenant_data, None, None, complete_reply()).await;
        assert_eq!(
            empty_tenant
                .service
                .invoke(
                    principal_for_tenant("tenant-empty"),
                    "req-empty-tenant".to_owned(),
                    command(false),
                )
                .await
                .err(),
            Some(LlmError::NotFound)
        );
        assert!(empty_tenant.store.begins.lock().expect("begins").is_empty());
        assert_eq!(empty_tenant.provider.calls.load(Ordering::SeqCst), 0);

        // Tenant B exists (with its own different model) but requests default's model name,
        // then successfully calls its own model.
        let mut data = snapshot_data(true);
        let mut tenant_b_data = snapshot_data(true);
        let tenant_b_model_id = tenant_b_data.assets[0].id;
        for asset in &mut tenant_b_data.assets {
            asset.tenant = "tenant-b".to_owned();
        }
        tenant_b_data.assets[0].name = "b-only-chat".to_owned();
        data.assets.extend(tenant_b_data.assets);

        let own_model_fixture = fixture(data.clone(), None, None, complete_reply()).await;
        assert_eq!(
            own_model_fixture
                .service
                .invoke(
                    principal_for_tenant("tenant-b"),
                    "req-other-model".to_owned(),
                    command(false),
                )
                .await
                .err(),
            Some(LlmError::NotFound)
        );
        assert!(
            own_model_fixture
                .store
                .begins
                .lock()
                .expect("begins")
                .is_empty()
        );
        assert_eq!(own_model_fixture.provider.calls.load(Ordering::SeqCst), 0);

        let mut own_model_command = command(false);
        own_model_command.logical_model = "b-only-chat".to_owned();
        own_model_fixture
            .store
            .authorized_group_ids
            .lock()
            .expect("groups")
            .insert(Uuid::from_u128(0xb01));
        own_model_fixture
            .service
            .invoke(
                principal_for_tenant("tenant-b"),
                "req-own-model".to_owned(),
                own_model_command,
            )
            .await
            .expect("tenant-b can call its own model");
        let begins = own_model_fixture.store.begins.lock().expect("begins");
        assert_eq!(begins.len(), 1);
        assert_eq!(begins[0].model_id, tenant_b_model_id);
    }
}
