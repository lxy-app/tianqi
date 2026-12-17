use std::{collections::BTreeSet, error::Error, fmt, net::SocketAddr, time::Duration};

use async_trait::async_trait;
use reqwest::{
    StatusCode,
    dns::{Addrs, Name, Resolve, Resolving},
};
use serde_json::{Map, Value};
use url::Url;

use super::super::provider_target::validate_ip;
use crate::{
    application::asset::{
        DiscoveredModel, DiscoveredModels, DiscoveredReasoningLevel, DiscoveryError,
        ProviderApiKey, ProviderConnection, ProviderModelDiscovery,
    },
    domain::asset::{InputModality, ProviderBaseUrl, ProviderProtocol, ReasoningLevelKey},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const DNS_TIMEOUT: Duration = Duration::from_secs(5);
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_MODELS: usize = 500;
const MAX_MODEL_ID_BYTES: usize = 256;
const MAX_ANTHROPIC_PAGES: usize = 5;
const ANTHROPIC_PAGE_LIMIT: &str = "100";
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// A single client is built by the composition root and shared by discoveries.
/// Redirects and proxies are disabled so every connection uses the validated
/// resolver below rather than delegating target selection to another actor.
pub(crate) struct HttpProviderModelDiscovery {
    client: reqwest::Client,
}

impl HttpProviderModelDiscovery {
    pub(crate) fn new() -> Result<Self, DiscoveryError> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .dns_resolver2(ValidatedDnsResolver)
            .build()
            .map_err(|_| DiscoveryError::UpstreamUnavailable)?;
        Ok(Self { client })
    }

    async fn discover_inner(
        &self,
        connection: &ProviderConnection,
        credential: &ProviderApiKey,
    ) -> Result<DiscoveredModels, DiscoveryError> {
        match connection.protocol {
            ProviderProtocol::OpenAiCompatible => {
                self.discover_openai(connection, credential).await
            }
            ProviderProtocol::AnthropicMessages => {
                match self.discover_anthropic(connection, credential).await {
                    Err(DiscoveryError::Unsupported) => {
                        // Some Anthropic-compatible endpoints (for example DeepSeek's
                        // /anthropic base URL) do not implement Anthropic's Models List
                        // operation but expose the OpenAI-compatible model list at the
                        // same origin. Keep the credential bound to that already
                        // validated origin and use the fixed /models operation there.
                        let origin = provider_origin_url(&connection.base_url)?;
                        self.discover_openai_at(&origin, credential).await
                    }
                    result => result,
                }
            }
        }
    }

    async fn discover_openai(
        &self,
        connection: &ProviderConnection,
        credential: &ProviderApiKey,
    ) -> Result<DiscoveredModels, DiscoveryError> {
        self.discover_openai_at(connection.base_url.url(), credential)
            .await
    }

    async fn discover_openai_at(
        &self,
        base: &Url,
        credential: &ProviderApiKey,
    ) -> Result<DiscoveredModels, DiscoveryError> {
        let response = self
            .client
            .get(openai_models_url_at(base)?)
            .bearer_auth(credential.as_str())
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let body = read_success_body(response).await?;
        let models = parse_openai_models(&body)?;
        let mut collector = ModelCollector::default();
        collector.extend(models);
        Ok(collector.finish(false))
    }

    async fn discover_anthropic(
        &self,
        connection: &ProviderConnection,
        credential: &ProviderApiKey,
    ) -> Result<DiscoveredModels, DiscoveryError> {
        let mut collector = ModelCollector::default();
        let mut after_id = None;
        let mut cursors = BTreeSet::new();
        let mut page_count = 0;

        loop {
            let response = self
                .client
                .get(anthropic_models_url(
                    &connection.base_url,
                    after_id.as_deref(),
                )?)
                .header("x-api-key", credential.as_str())
                .header("anthropic-version", ANTHROPIC_VERSION)
                .send()
                .await
                .map_err(map_reqwest_error)?;
            let body = read_success_body(response).await?;
            let page = parse_anthropic_page(&body)?;
            page_count += 1;

            // Validate a continuation before allowing an item limit to stop the
            // loop; a malformed cursor is never converted into successful truncation.
            let next_cursor = advance_cursor(page.has_more, page.last_id, &mut cursors)?;
            let has_more = page.has_more;
            collector.extend(page.items);

            if collector.truncated {
                return Ok(collector.finish(has_more));
            }
            if !has_more {
                return Ok(collector.finish(false));
            }
            if collector.items.len() == MAX_MODELS || page_count == MAX_ANTHROPIC_PAGES {
                return Ok(collector.finish(true));
            }
            after_id = next_cursor;
        }
    }
}

#[async_trait]
impl ProviderModelDiscovery for HttpProviderModelDiscovery {
    async fn discover(
        &self,
        connection: &ProviderConnection,
        credential: &ProviderApiKey,
    ) -> Result<DiscoveredModels, DiscoveryError> {
        tokio::time::timeout(
            DISCOVERY_TIMEOUT,
            self.discover_inner(connection, credential),
        )
        .await
        .map_err(|_| DiscoveryError::Timeout)?
    }
}

struct ValidatedDnsResolver;

impl Resolve for ValidatedDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let hostname = name.as_str().to_owned();
        Box::pin(async move {
            let allow_loopback = hostname.eq_ignore_ascii_case("localhost");
            let addresses =
                tokio::time::timeout(DNS_TIMEOUT, tokio::net::lookup_host((hostname.as_str(), 0)))
                    .await
                    .map_err(|_| dns_failure(DnsFailure::Timeout))?
                    .map_err(|_| dns_failure(DnsFailure::Rejected))?;

            let validated = validate_resolved_addresses(addresses, allow_loopback)?;
            Ok(Box::new(validated.into_iter()) as Addrs)
        })
    }
}

fn validate_resolved_addresses(
    addresses: impl IntoIterator<Item = SocketAddr>,
    allow_loopback: bool,
) -> Result<Vec<SocketAddr>, Box<dyn Error + Send + Sync>> {
    let mut validated = Vec::new();
    for address in addresses {
        validate_ip(address.ip(), allow_loopback).map_err(|_| dns_failure(DnsFailure::Rejected))?;
        // Preserve the exact validated SocketAddr. Reqwest only fills its port
        // from the fixed operation URL and performs no second free DNS.
        validated.push(address);
    }
    if validated.is_empty() {
        return Err(dns_failure(DnsFailure::Rejected));
    }
    Ok(validated)
}

#[derive(Clone, Copy, Debug)]
enum DnsFailure {
    Timeout,
    Rejected,
}

impl fmt::Display for DnsFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => formatter.write_str("provider DNS resolution timed out"),
            Self::Rejected => formatter.write_str("provider DNS resolution was rejected"),
        }
    }
}

impl Error for DnsFailure {}

fn dns_failure(failure: DnsFailure) -> Box<dyn Error + Send + Sync> {
    Box::new(failure)
}

fn map_reqwest_error(error: reqwest::Error) -> DiscoveryError {
    if error.is_timeout() {
        return DiscoveryError::Timeout;
    }
    let mut source = error.source();
    while let Some(current) = source {
        if current
            .downcast_ref::<DnsFailure>()
            .is_some_and(|failure| matches!(failure, DnsFailure::Timeout))
        {
            return DiscoveryError::Timeout;
        }
        source = current.source();
    }
    DiscoveryError::UpstreamUnavailable
}

fn openai_models_url_at(base: &Url) -> Result<Url, DiscoveryError> {
    append_url_segments(base, &["models"])
}

fn provider_origin_url(base: &ProviderBaseUrl) -> Result<Url, DiscoveryError> {
    Url::parse(&base.url().origin().ascii_serialization()).map_err(|_| DiscoveryError::Unsupported)
}

fn anthropic_models_url(
    base: &ProviderBaseUrl,
    after_id: Option<&str>,
) -> Result<Url, DiscoveryError> {
    let path_is_v1 = base.url().path().trim_end_matches('/').ends_with("/v1");
    let mut url = if path_is_v1 {
        append_url_segments(base.url(), &["models"])?
    } else {
        append_url_segments(base.url(), &["v1", "models"])?
    };
    let mut query = url.query_pairs_mut();
    query.clear().append_pair("limit", ANTHROPIC_PAGE_LIMIT);
    if let Some(after_id) = after_id {
        query.append_pair("after_id", after_id);
    }
    drop(query);
    Ok(url)
}

fn append_url_segments(base: &Url, appended: &[&str]) -> Result<Url, DiscoveryError> {
    let mut url = base.clone();
    {
        let mut path = url
            .path_segments_mut()
            .map_err(|_| DiscoveryError::Unsupported)?;
        path.pop_if_empty();
        for segment in appended {
            path.push(segment);
        }
    }
    Ok(url)
}

async fn read_success_body(mut response: reqwest::Response) -> Result<Vec<u8>, DiscoveryError> {
    let status = response.status();
    if !status.is_success() {
        // Dropping the response without consuming it deliberately avoids copying
        // upstream error bodies into logs, errors, or gateway responses.
        return Err(map_status(status));
    }
    validate_content_length(response.content_length())?;
    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => append_body_chunk(&mut body, &chunk)?,
            Ok(None) => return Ok(body),
            Err(error) => return Err(map_reqwest_error(error)),
        }
    }
}

fn map_status(status: StatusCode) -> DiscoveryError {
    match status.as_u16() {
        401 | 403 => DiscoveryError::UpstreamUnauthorized,
        404 | 405 | 501 => DiscoveryError::Unsupported,
        429 => DiscoveryError::RateLimited,
        _ => DiscoveryError::UpstreamUnavailable,
    }
}

fn validate_content_length(content_length: Option<u64>) -> Result<(), DiscoveryError> {
    if content_length.is_some_and(|length| length > MAX_RESPONSE_BYTES as u64) {
        return Err(DiscoveryError::InvalidResponse);
    }
    Ok(())
}

fn append_body_chunk(body: &mut Vec<u8>, chunk: &[u8]) -> Result<(), DiscoveryError> {
    if body.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
        return Err(DiscoveryError::InvalidResponse);
    }
    body.extend_from_slice(chunk);
    Ok(())
}

struct AnthropicPage {
    items: Vec<DiscoveredModel>,
    has_more: bool,
    last_id: Option<String>,
}

fn parse_openai_models(body: &[u8]) -> Result<Vec<DiscoveredModel>, DiscoveryError> {
    let value: Value = serde_json::from_slice(body).map_err(|_| DiscoveryError::InvalidResponse)?;
    parse_data_models(&value, ProviderProtocol::OpenAiCompatible)
}

fn parse_anthropic_page(body: &[u8]) -> Result<AnthropicPage, DiscoveryError> {
    let value: Value = serde_json::from_slice(body).map_err(|_| DiscoveryError::InvalidResponse)?;
    let items = parse_data_models(&value, ProviderProtocol::AnthropicMessages)?;
    let object = value.as_object().ok_or(DiscoveryError::InvalidResponse)?;
    let has_more = object
        .get("has_more")
        .and_then(Value::as_bool)
        .ok_or(DiscoveryError::InvalidResponse)?;
    let last_id = optional_string(object, "last_id")?.map(str::to_owned);
    Ok(AnthropicPage {
        items,
        has_more,
        last_id,
    })
}

fn parse_data_models(
    value: &Value,
    protocol: ProviderProtocol,
) -> Result<Vec<DiscoveredModel>, DiscoveryError> {
    let data = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or(DiscoveryError::InvalidResponse)?;
    data.iter()
        .map(|item| parse_model(item, protocol))
        .collect()
}

fn parse_model(
    value: &Value,
    protocol: ProviderProtocol,
) -> Result<DiscoveredModel, DiscoveryError> {
    let object = value.as_object().ok_or(DiscoveryError::InvalidResponse)?;
    let upstream_model = object
        .get("id")
        .and_then(Value::as_str)
        .ok_or(DiscoveryError::InvalidResponse)?;
    validate_model_id(upstream_model)?;

    let display_name = match protocol {
        ProviderProtocol::OpenAiCompatible => match object.get("name") {
            Some(Value::String(name)) => Some(name.clone()),
            None | Some(Value::Null) => optional_string(object, "display_name")?.map(str::to_owned),
            Some(_) => return Err(DiscoveryError::InvalidResponse),
        },
        ProviderProtocol::AnthropicMessages => {
            optional_string(object, "display_name")?.map(str::to_owned)
        }
    };
    let max_context_tokens = optional_token_limit(object.get("context_window"))?;
    let max_output_tokens = optional_token_limit(object.get("max_output_tokens"))?;
    if matches!(
        (max_context_tokens, max_output_tokens),
        (Some(context), Some(output)) if output > context
    ) {
        return Err(DiscoveryError::InvalidResponse);
    }

    Ok(DiscoveredModel {
        upstream_model: upstream_model.to_owned(),
        display_name,
        max_context_tokens,
        max_output_tokens,
        input_modalities: parse_input_modalities(object.get("input_modalities"))?,
        reasoning_levels: parse_reasoning_levels(object.get("effort"))?,
    })
}

fn validate_model_id(value: &str) -> Result<(), DiscoveryError> {
    if value.is_empty()
        || value.trim().is_empty()
        || value != value.trim()
        || value.len() > MAX_MODEL_ID_BYTES
        || value.chars().any(char::is_control)
    {
        return Err(DiscoveryError::InvalidResponse);
    }
    Ok(())
}

fn optional_string<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, DiscoveryError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(DiscoveryError::InvalidResponse),
    }
}

fn optional_token_limit(value: Option<&Value>) -> Result<Option<u32>, DiscoveryError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => {
            let value = number
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .filter(|value| *value > 0)
                .ok_or(DiscoveryError::InvalidResponse)?;
            Ok(Some(value))
        }
        Some(_) => Err(DiscoveryError::InvalidResponse),
    }
}

fn parse_input_modalities(
    value: Option<&Value>,
) -> Result<BTreeSet<InputModality>, DiscoveryError> {
    let Some(value) = value else {
        return Ok(BTreeSet::from([InputModality::Text]));
    };
    if value.is_null() {
        return Ok(BTreeSet::from([InputModality::Text]));
    }
    let values = value.as_array().ok_or(DiscoveryError::InvalidResponse)?;
    if values.is_empty() {
        return Err(DiscoveryError::InvalidResponse);
    }
    let mut modalities = BTreeSet::new();
    for value in values {
        let value = value.as_str().ok_or(DiscoveryError::InvalidResponse)?;
        let modality = InputModality::from_str(value).ok_or(DiscoveryError::InvalidResponse)?;
        modalities.insert(modality);
    }
    Ok(modalities)
}

fn parse_reasoning_levels(
    effort: Option<&Value>,
) -> Result<Vec<DiscoveredReasoningLevel>, DiscoveryError> {
    let Some(effort) = effort else {
        return Ok(Vec::new());
    };
    if effort.is_null() {
        return Ok(Vec::new());
    }
    let effort = effort.as_object().ok_or(DiscoveryError::InvalidResponse)?;
    let levels = match effort.get("supported_levels") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(levels)) => levels,
        Some(_) => return Err(DiscoveryError::InvalidResponse),
    };

    let mut seen = BTreeSet::new();
    let mut discovered = Vec::new();
    for value in levels {
        let Some(api_value) = value.as_str() else {
            continue;
        };
        let Some(level) = ReasoningLevelKey::from_str(api_value) else {
            continue;
        };
        if level == ReasoningLevelKey::Off || !seen.insert(level) {
            continue;
        }
        discovered.push(DiscoveredReasoningLevel {
            level,
            api_value: api_value.to_owned(),
        });
    }
    Ok(discovered)
}

fn advance_cursor(
    has_more: bool,
    last_id: Option<String>,
    seen: &mut BTreeSet<String>,
) -> Result<Option<String>, DiscoveryError> {
    if !has_more {
        return Ok(None);
    }
    let cursor = last_id
        .filter(|cursor| !cursor.is_empty())
        .ok_or(DiscoveryError::InvalidResponse)?;
    validate_model_id(&cursor)?;
    if !seen.insert(cursor.clone()) {
        return Err(DiscoveryError::InvalidResponse);
    }
    Ok(Some(cursor))
}

#[derive(Default)]
struct ModelCollector {
    items: Vec<DiscoveredModel>,
    ids: BTreeSet<String>,
    truncated: bool,
}

impl ModelCollector {
    fn extend(&mut self, models: Vec<DiscoveredModel>) {
        for model in models {
            if self.ids.contains(&model.upstream_model) {
                continue;
            }
            self.ids.insert(model.upstream_model.clone());
            if self.items.len() == MAX_MODELS {
                self.truncated = true;
            } else {
                self.items.push(model);
            }
        }
    }

    fn finish(mut self, has_more: bool) -> DiscoveredModels {
        self.truncated |= has_more;
        DiscoveredModels {
            items: self.items,
            truncated: self.truncated,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(value: &str) -> ProviderBaseUrl {
        ProviderBaseUrl::parse(value).expect("valid test base URL")
    }

    fn model(id: &str) -> DiscoveredModel {
        DiscoveredModel {
            upstream_model: id.to_owned(),
            display_name: None,
            max_context_tokens: None,
            max_output_tokens: None,
            input_modalities: BTreeSet::from([InputModality::Text]),
            reasoning_levels: Vec::new(),
        }
    }

    #[test]
    fn shared_client_construction_does_not_access_an_upstream() {
        HttpProviderModelDiscovery::new().expect("construct bounded HTTP client");
    }

    #[test]
    fn resolved_addresses_are_returned_exactly_and_fail_closed_as_a_set() {
        let addresses = vec![
            "8.8.8.8:80".parse().expect("valid socket address"),
            "1.1.1.1:443".parse().expect("valid socket address"),
        ];
        assert_eq!(
            validate_resolved_addresses(addresses.clone(), false).expect("public addresses"),
            addresses
        );
        assert!(validate_resolved_addresses(Vec::<SocketAddr>::new(), false).is_err());
        assert!(
            validate_resolved_addresses(
                vec![
                    "8.8.8.8:80".parse().expect("valid socket address"),
                    "169.254.169.254:80".parse().expect("valid socket address"),
                ],
                false
            )
            .is_err()
        );
        assert!(
            validate_resolved_addresses(
                vec!["127.0.0.1:8080".parse().expect("valid socket address")],
                false
            )
            .is_err()
        );
        assert_eq!(
            validate_resolved_addresses(
                vec!["127.0.0.1:8080".parse().expect("valid socket address")],
                true
            )
            .expect("localhost-only loopback exception"),
            vec!["127.0.0.1:8080".parse().expect("valid socket address")]
        );
    }

    #[test]
    fn openai_url_matrix_preserves_prefix_and_appends_one_models_segment() {
        for (input, expected) in [
            (
                "https://api.deepseek.com",
                "https://api.deepseek.com/models",
            ),
            (
                "https://api.deepseek.com/",
                "https://api.deepseek.com/models",
            ),
            (
                "https://api.deepseek.com/v1",
                "https://api.deepseek.com/v1/models",
            ),
            (
                "https://api.deepseek.com/v1/",
                "https://api.deepseek.com/v1/models",
            ),
            (
                "https://gateway.example/proxy/openai",
                "https://gateway.example/proxy/openai/models",
            ),
            (
                "https://gateway.example/proxy/openai/",
                "https://gateway.example/proxy/openai/models",
            ),
        ] {
            assert_eq!(
                openai_models_url_at(base(input).url())
                    .expect("build URL")
                    .as_str(),
                expected
            );
        }
    }

    #[test]
    fn provider_origin_url_drops_the_configured_base_path() {
        assert_eq!(
            provider_origin_url(&base("https://api.deepseek.com/anthropic"))
                .expect("origin")
                .as_str(),
            "https://api.deepseek.com/"
        );
        assert_eq!(
            openai_models_url_at(
                &provider_origin_url(&base("https://api.deepseek.com/anthropic/v1"))
                    .expect("origin")
            )
            .expect("models URL")
            .as_str(),
            "https://api.deepseek.com/models"
        );
    }

    #[tokio::test]
    async fn anthropic_discovery_falls_back_to_same_origin_openai_models() {
        use axum::{
            Router,
            http::{HeaderMap, StatusCode},
            routing::get,
        };

        let observed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let observed_route = observed.clone();
        let app = Router::new()
            .route(
                "/anthropic/v1/models",
                get(|| async { StatusCode::NOT_FOUND }),
            )
            .route(
                "/models",
                get(move |headers: HeaderMap| {
                    let observed = observed_route.clone();
                    async move {
                        observed.lock().expect("observed headers").push(
                            headers
                                .get("authorization")
                                .and_then(|value| value.to_str().ok())
                                .unwrap_or_default()
                                .to_owned(),
                        );
                        axum::Json(serde_json::json!({
                            "data": [{"id": "deepseek-v4.1-flash"}]
                        }))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock provider");
        let address = listener.local_addr().expect("mock address");
        let server = tokio::spawn(async move {
            axum::serve(listener, app)
                .await
                .expect("serve mock provider");
        });
        let connection = ProviderConnection {
            provider_id: uuid::Uuid::new_v4(),
            provider_name: "deepseek".to_owned(),
            protocol: ProviderProtocol::AnthropicMessages,
            base_url: base(&format!("http://{address}/anthropic")),
        };
        let discovery = HttpProviderModelDiscovery::new().expect("construct bounded HTTP client");

        let result = discovery
            .discover(&connection, &ProviderApiKey::new("sk-test".to_owned()))
            .await
            .expect("Anthropic discovery should fall back to same-origin /models");

        assert_eq!(result.items, vec![model("deepseek-v4.1-flash")]);
        assert_eq!(
            observed.lock().expect("observed headers").as_slice(),
            &["Bearer sk-test"]
        );
        server.abort();
    }

    #[test]
    fn anthropic_url_matrix_handles_v1_and_fixed_pagination_query() {
        for (input, expected_path) in [
            ("https://api.anthropic.com", "/v1/models"),
            ("https://api.anthropic.com/", "/v1/models"),
            ("https://api.anthropic.com/v1", "/v1/models"),
            ("https://api.anthropic.com/v1/", "/v1/models"),
            ("https://gateway.example/prefix", "/prefix/v1/models"),
            ("https://gateway.example/prefix/v1", "/prefix/v1/models"),
            ("https://gateway.example/prefix/v1/", "/prefix/v1/models"),
        ] {
            let url = anthropic_models_url(&base(input), None).expect("build URL");
            assert_eq!(url.path(), expected_path);
            assert_eq!(url.query(), Some("limit=100"));
        }

        let url = anthropic_models_url(&base("https://api.anthropic.com/v1"), Some("id/2"))
            .expect("build continuation URL");
        let query = url.query_pairs().collect::<Vec<_>>();
        assert_eq!(
            query,
            vec![
                ("limit".into(), "100".into()),
                ("after_id".into(), "id/2".into())
            ]
        );
    }

    #[test]
    fn openai_parsing_uses_name_then_display_name_and_defaults_to_text() {
        let models = parse_openai_models(
            br#"{
                "object":"list",
                "data":[
                    {"id":"model-a","name":"Friendly A","display_name":"Ignored"},
                    {"id":"model-b","display_name":"Friendly B"},
                    {"id":"model-c","name":null,"display_name":"Fallback C"},
                    {"id":"model-d"}
                ],
                "ignored":{"anything":true}
            }"#,
        )
        .expect("valid OpenAI models");
        assert_eq!(models.len(), 4);
        assert_eq!(models[0].display_name.as_deref(), Some("Friendly A"));
        assert_eq!(models[1].display_name.as_deref(), Some("Friendly B"));
        assert_eq!(models[2].display_name.as_deref(), Some("Fallback C"));
        assert_eq!(models[3].display_name, None);
        assert!(
            models
                .iter()
                .all(|model| model.input_modalities == BTreeSet::from([InputModality::Text]))
        );
        assert!(models.iter().all(|model| model.reasoning_levels.is_empty()));
    }

    #[test]
    fn anthropic_parsing_extracts_only_supported_metadata() {
        let page = parse_anthropic_page(
            br#"{
                "data":[{
                    "id":"claude-example",
                    "display_name":"Claude Example",
                    "context_window":200000,
                    "max_output_tokens":64000,
                    "input_modalities":["text","image"],
                    "effort":{"supported_levels":["low","medium","high","max","off","future",42,"low"]},
                    "unknown_field":"ignored"
                }],
                "has_more":true,
                "last_id":"claude-example"
            }"#,
        )
        .expect("valid Anthropic page");
        assert!(page.has_more);
        assert_eq!(page.last_id.as_deref(), Some("claude-example"));
        assert_eq!(page.items.len(), 1);
        let model = &page.items[0];
        assert_eq!(model.max_context_tokens, Some(200_000));
        assert_eq!(model.max_output_tokens, Some(64_000));
        assert_eq!(
            model.input_modalities,
            BTreeSet::from([InputModality::Text, InputModality::Image])
        );
        assert_eq!(
            model
                .reasoning_levels
                .iter()
                .map(|level| (level.level, level.api_value.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (ReasoningLevelKey::Low, "low"),
                (ReasoningLevelKey::Medium, "medium"),
                (ReasoningLevelKey::High, "high"),
                (ReasoningLevelKey::Max, "max")
            ]
        );
    }

    #[test]
    fn empty_model_lists_are_successful() {
        assert!(
            parse_openai_models(br#"{"data":[]}"#)
                .expect("empty OpenAI list")
                .is_empty()
        );
        let page = parse_anthropic_page(br#"{"data":[],"has_more":false,"last_id":null}"#)
            .expect("empty Anthropic page");
        assert!(page.items.is_empty());
        assert!(!page.has_more);
    }

    #[test]
    fn malformed_data_and_model_ids_are_rejected() {
        for body in [
            &br#"{"data":{}}"#[..],
            &br#"{}"#[..],
            &br#"{"data":[{}]}"#[..],
            &br#"{"data":[{"id":null}]}"#[..],
            &br#"{"data":[{"id":""}]}"#[..],
            &br#"{"data":[{"id":"   "}]}"#[..],
            &br#"{"data":[{"id":" leading"}]}"#[..],
            &br#"{"data":[{"id":"trailing\n"}]}"#[..],
            &br#"{"data":["not-an-object"]}"#[..],
            b"not-json",
        ] {
            assert!(matches!(
                parse_openai_models(body),
                Err(DiscoveryError::InvalidResponse)
            ));
        }

        let long_id = "x".repeat(MAX_MODEL_ID_BYTES + 1);
        let body = serde_json::to_vec(&serde_json::json!({"data":[{"id":long_id}]}))
            .expect("serialize test JSON");
        assert!(matches!(
            parse_openai_models(&body),
            Err(DiscoveryError::InvalidResponse)
        ));
    }

    #[test]
    fn malformed_or_inconsistent_numeric_metadata_is_rejected() {
        for model in [
            serde_json::json!({"id":"m","context_window":0}),
            serde_json::json!({"id":"m","max_output_tokens":0}),
            serde_json::json!({"id":"m","context_window":4_294_967_296_u64}),
            serde_json::json!({"id":"m","max_output_tokens":4_294_967_296_u64}),
            serde_json::json!({"id":"m","context_window":-1}),
            serde_json::json!({"id":"m","context_window":1.5}),
            serde_json::json!({"id":"m","context_window":"1000"}),
            serde_json::json!({"id":"m","context_window":100,"max_output_tokens":101}),
        ] {
            let body = serde_json::to_vec(&serde_json::json!({"data":[model]}))
                .expect("serialize test JSON");
            assert!(matches!(
                parse_openai_models(&body),
                Err(DiscoveryError::InvalidResponse)
            ));
        }
    }

    #[test]
    fn malformed_modalities_and_reasoning_containers_are_rejected() {
        for model in [
            serde_json::json!({"id":"m","input_modalities":[]}),
            serde_json::json!({"id":"m","input_modalities":["audio"]}),
            serde_json::json!({"id":"m","input_modalities":"text"}),
            serde_json::json!({"id":"m","input_modalities":[null]}),
            serde_json::json!({"id":"m","effort":[]}),
            serde_json::json!({"id":"m","effort":{"supported_levels":"high"}}),
        ] {
            let body = serde_json::to_vec(&serde_json::json!({"data":[model]}))
                .expect("serialize test JSON");
            assert!(matches!(
                parse_openai_models(&body),
                Err(DiscoveryError::InvalidResponse)
            ));
        }
    }

    #[test]
    fn collector_deduplicates_exact_ids_and_truncates_after_500_unique_items() {
        let mut collector = ModelCollector::default();
        collector.extend(vec![
            model("same"),
            model("same"),
            model("Same"),
            model("other"),
        ]);
        let result = collector.finish(false);
        assert!(!result.truncated);
        assert_eq!(
            result
                .items
                .iter()
                .map(|model| model.upstream_model.as_str())
                .collect::<Vec<_>>(),
            vec!["same", "Same", "other"]
        );

        let models = (0..=MAX_MODELS)
            .map(|index| model(&format!("model-{index}")))
            .collect();
        let mut collector = ModelCollector::default();
        collector.extend(models);
        let result = collector.finish(false);
        assert!(result.truncated);
        assert_eq!(result.items.len(), MAX_MODELS);
        assert_eq!(result.items[0].upstream_model, "model-0");
        assert_eq!(result.items[MAX_MODELS - 1].upstream_model, "model-499");
    }

    #[test]
    fn anthropic_cursor_must_be_present_nonempty_and_nonrepeating() {
        let mut seen = BTreeSet::new();
        assert!(matches!(
            advance_cursor(true, None, &mut seen),
            Err(DiscoveryError::InvalidResponse)
        ));
        assert!(matches!(
            advance_cursor(true, Some(String::new()), &mut seen),
            Err(DiscoveryError::InvalidResponse)
        ));
        assert_eq!(
            advance_cursor(true, Some("cursor-a".to_owned()), &mut seen).expect("first cursor"),
            Some("cursor-a".to_owned())
        );
        assert_eq!(
            advance_cursor(true, Some("cursor-b".to_owned()), &mut seen).expect("new cursor"),
            Some("cursor-b".to_owned())
        );
        assert!(matches!(
            advance_cursor(true, Some("cursor-a".to_owned()), &mut seen),
            Err(DiscoveryError::InvalidResponse)
        ));
        assert_eq!(
            advance_cursor(false, None, &mut seen).expect("terminal page"),
            None
        );
    }

    #[test]
    fn anthropic_pagination_flags_missing_or_malformed_cursor_metadata() {
        for body in [
            &br#"{"data":[],"has_more":true}"#[..],
            &br#"{"data":[],"has_more":true,"last_id":null}"#[..],
            &br#"{"data":[],"has_more":true,"last_id":42}"#[..],
            &br#"{"data":[],"last_id":null}"#[..],
            &br#"{"data":[],"has_more":"false","last_id":null}"#[..],
        ] {
            let result = parse_anthropic_page(body).and_then(|page| {
                advance_cursor(page.has_more, page.last_id, &mut BTreeSet::new())?;
                Ok(())
            });
            assert!(matches!(result, Err(DiscoveryError::InvalidResponse)));
        }
    }

    #[test]
    fn body_limits_and_status_mapping_do_not_require_an_upstream() {
        assert_eq!(validate_content_length(None), Ok(()));
        assert_eq!(
            validate_content_length(Some(MAX_RESPONSE_BYTES as u64)),
            Ok(())
        );
        assert!(matches!(
            validate_content_length(Some(MAX_RESPONSE_BYTES as u64 + 1)),
            Err(DiscoveryError::InvalidResponse)
        ));
        let mut body = vec![0; MAX_RESPONSE_BYTES];
        assert!(matches!(
            append_body_chunk(&mut body, &[1]),
            Err(DiscoveryError::InvalidResponse)
        ));

        assert_eq!(
            map_status(StatusCode::UNAUTHORIZED),
            DiscoveryError::UpstreamUnauthorized
        );
        assert_eq!(
            map_status(StatusCode::FORBIDDEN),
            DiscoveryError::UpstreamUnauthorized
        );
        assert_eq!(
            map_status(StatusCode::NOT_FOUND),
            DiscoveryError::Unsupported
        );
        assert_eq!(
            map_status(StatusCode::METHOD_NOT_ALLOWED),
            DiscoveryError::Unsupported
        );
        assert_eq!(
            map_status(StatusCode::NOT_IMPLEMENTED),
            DiscoveryError::Unsupported
        );
        assert_eq!(
            map_status(StatusCode::TOO_MANY_REQUESTS),
            DiscoveryError::RateLimited
        );
        assert_eq!(
            map_status(StatusCode::BAD_GATEWAY),
            DiscoveryError::UpstreamUnavailable
        );
        assert_eq!(
            map_status(StatusCode::FOUND),
            DiscoveryError::UpstreamUnavailable
        );
    }
}
