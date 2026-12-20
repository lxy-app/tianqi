use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt as _;
use reqwest::header::CONTENT_LENGTH;
use reqwest::redirect::Policy;
use serde_json::Value;

use super::provider::ValidatedDnsResolver;
use crate::application::mcp::{McpRestError, McpRestExecutor, McpRestRequest, McpRestResponse};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// Executes only the fixed GET operation constructed from registered MCP
/// assets. Redirects and proxies are disabled; DNS is validated on every
/// connection and the caller supplies only schema-validated scalar arguments.
pub(crate) struct HttpMcpRestExecutor {
    client: reqwest::Client,
}

impl HttpMcpRestExecutor {
    pub(crate) fn new() -> Result<Self, McpRestError> {
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .dns_resolver2(ValidatedDnsResolver)
            .build()
            .map_err(|_| McpRestError::Unavailable)?;
        Ok(Self { client })
    }
}

#[async_trait]
impl McpRestExecutor for HttpMcpRestExecutor {
    async fn execute(&self, request: McpRestRequest) -> Result<McpRestResponse, McpRestError> {
        let url = request
            .operation
            .build_url(&request.base_url, &request.arguments)
            .map_err(|_| McpRestError::Rejected)?;
        let timeout = Duration::from_secs(u64::from(request.timeout_seconds));
        let response = self
            .client
            .get(url)
            .timeout(timeout)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        if !response.status().is_success() {
            return Err(McpRestError::Status(response.status().as_u16()));
        }
        if response
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
        {
            return Err(McpRestError::TooLarge);
        }

        let mut stream = response.bytes_stream();
        let mut body = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(map_reqwest_error)?;
            if body.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                return Err(McpRestError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        match serde_json::from_slice::<Value>(&body) {
            Ok(value) => Ok(McpRestResponse::Json(value)),
            Err(_) => String::from_utf8(body)
                .map(McpRestResponse::Text)
                .map_err(|_| McpRestError::InvalidResponse),
        }
    }
}

fn map_reqwest_error(error: reqwest::Error) -> McpRestError {
    if error.is_timeout() {
        McpRestError::Timeout
    } else if error.is_connect() || error.is_request() || error.is_body() {
        McpRestError::Unavailable
    } else {
        McpRestError::InvalidResponse
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use tokio::{
        io::{AsyncReadExt as _, AsyncWriteExt as _},
        net::TcpListener,
    };

    use super::*;
    use crate::domain::mcp::{
        McpHttpMethod, McpPathTemplate, McpRestBaseUrl, McpRestOperationDefinition,
    };

    fn operation() -> McpRestOperationDefinition {
        McpRestOperationDefinition {
            name: "test.get".to_owned(),
            method: McpHttpMethod::Get,
            path_template: McpPathTemplate::parse("/test").expect("path"),
            query_parameters: Vec::new(),
        }
    }

    fn request(base_url: &str, timeout_seconds: u32) -> McpRestRequest {
        McpRestRequest {
            base_url: McpRestBaseUrl::parse(base_url).expect("base URL"),
            operation: operation(),
            arguments: BTreeMap::new(),
            timeout_seconds,
        }
    }

    async fn spawn_server(
        response: Vec<u8>,
        delay: std::time::Duration,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test server");
        let address = listener.local_addr().expect("test server address");
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept request");
            let mut request = Vec::new();
            let mut buffer = [0_u8; 2048];
            loop {
                let read = stream.read(&mut buffer).await.expect("read request");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            stream.write_all(&response).await.expect("write response");
        });
        (format!("http://{address}"), task)
    }

    fn json_response(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .into_bytes()
    }

    #[tokio::test]
    async fn json_and_text_responses_are_bounded_and_mapped() {
        let executor = HttpMcpRestExecutor::new().expect("executor");
        let (base_url, server) =
            spawn_server(json_response(r#"{"ok":true}"#), Duration::ZERO).await;
        let response = executor
            .execute(request(&base_url, 5))
            .await
            .expect("JSON response");
        assert!(matches!(response, McpRestResponse::Json(value) if value["ok"] == true));
        server.abort();

        let (base_url, server) = spawn_server(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"
                .to_vec(),
            Duration::ZERO,
        )
        .await;
        let response = executor
            .execute(request(&base_url, 5))
            .await
            .expect("text response");
        assert!(matches!(response, McpRestResponse::Text(text) if text == "hello"));
        server.abort();
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let executor = HttpMcpRestExecutor::new().expect("executor");
        let (base_url, server) = spawn_server(
            b"HTTP/1.1 302 Found\r\nLocation: http://example.com/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_vec(),
            Duration::ZERO,
        )
        .await;
        let result = executor.execute(request(&base_url, 5)).await;
        assert_eq!(result.err(), Some(McpRestError::Status(302)));
        server.abort();
    }

    #[tokio::test]
    async fn oversized_content_length_and_chunked_bodies_are_rejected() {
        let executor = HttpMcpRestExecutor::new().expect("executor");
        let (base_url, server) = spawn_server(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                MAX_RESPONSE_BYTES + 1
            )
            .into_bytes(),
            Duration::ZERO,
        )
        .await;
        assert_eq!(
            executor.execute(request(&base_url, 5)).await.err(),
            Some(McpRestError::TooLarge)
        );
        server.abort();

        let big_chunk = "a".repeat(MAX_RESPONSE_BYTES + 1);
        let body = format!("{:x}\r\n{}\r\n0\r\n\r\n", big_chunk.len(), big_chunk);
        let (base_url, server) = spawn_server(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{body}"
            )
            .into_bytes(),
            Duration::ZERO,
        )
        .await;
        assert_eq!(
            executor.execute(request(&base_url, 5)).await.err(),
            Some(McpRestError::TooLarge)
        );
        server.abort();
    }

    #[tokio::test]
    async fn a_slow_upstream_times_out() {
        let executor = HttpMcpRestExecutor::new().expect("executor");
        let (base_url, server) =
            spawn_server(json_response(r#"{"ok":true}"#), Duration::from_secs(2)).await;
        assert_eq!(
            executor.execute(request(&base_url, 1)).await.err(),
            Some(McpRestError::Timeout)
        );
        server.abort();
    }
}
