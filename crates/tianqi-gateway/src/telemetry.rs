use std::error::Error;

use tracing::Dispatch;
use tracing_subscriber::{EnvFilter, fmt::MakeWriter};

use crate::config::LogFormat;

/// Installs process-wide structured tracing without enabling request-body or
/// header capture.
pub fn init(filter: &str, format: LogFormat) -> Result<(), Box<dyn Error + Send + Sync>> {
    let subscriber = subscriber(filter, format, std::io::stdout)?;
    tracing::dispatcher::set_global_default(subscriber)?;
    Ok(())
}

pub(crate) fn subscriber<W>(
    filter: &str,
    format: LogFormat,
    writer: W,
) -> Result<Dispatch, Box<dyn Error + Send + Sync>>
where
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    let filter = EnvFilter::try_new(filter)?;
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .with_writer(writer);

    let subscriber = match format {
        LogFormat::Pretty => Dispatch::new(builder.pretty().finish()),
        LogFormat::Json => {
            Dispatch::new(builder.json().flatten_event(true).with_ansi(false).finish())
        }
    };
    Ok(subscriber)
}

#[cfg(test)]
mod tests {
    use std::{
        io::{self, Write},
        sync::{Arc, Mutex},
    };

    use axum::{
        body::Body,
        http::{Request, StatusCode},
        response::Response,
    };
    use serde_json::Value;
    use tower::ServiceExt;
    use tracing_subscriber::fmt::MakeWriter;

    use super::subscriber;
    use crate::{config::LogFormat, router::build_router, state::AppState};

    #[derive(Clone, Default)]
    struct TestWriter {
        buffer: Arc<Mutex<Vec<u8>>>,
    }

    impl TestWriter {
        fn contents(&self) -> String {
            String::from_utf8(self.buffer.lock().expect("log buffer should lock").clone())
                .expect("log output should be UTF-8")
        }
    }

    struct TestWriterGuard {
        buffer: Arc<Mutex<Vec<u8>>>,
    }

    impl Write for TestWriterGuard {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.buffer
                .lock()
                .map_err(|_| io::Error::other("log buffer is poisoned"))?
                .extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'writer> MakeWriter<'writer> for TestWriter {
        type Writer = TestWriterGuard;

        fn make_writer(&'writer self) -> Self::Writer {
            TestWriterGuard {
                buffer: Arc::clone(&self.buffer),
            }
        }
    }

    async fn capture_request(state: AppState, request: Request<Body>) -> (Response, String) {
        let writer = TestWriter::default();
        let dispatch = subscriber("info", LogFormat::Json, writer.clone())
            .expect("test subscriber should build");
        let _guard = tracing::dispatcher::set_default(&dispatch);
        let response = build_router(state)
            .oneshot(request)
            .await
            .expect("router should not fail");
        (response, writer.contents())
    }

    fn single_json_event(output: &str) -> Value {
        let mut lines = output.lines();
        let line = lines.next().expect("one log event should be written");
        assert!(
            lines.next().is_none(),
            "expected exactly one log event, got: {output}"
        );
        serde_json::from_str(line).expect("log event should be valid JSON")
    }

    #[test]
    fn pretty_format_writes_human_readable_output() {
        let writer = TestWriter::default();
        let dispatch = subscriber("info", LogFormat::Pretty, writer.clone())
            .expect("pretty subscriber should build");

        tracing::dispatcher::with_default(&dispatch, || {
            tracing::info!(answer = 42, "telemetry test");
        });

        let output = writer.contents();
        assert!(output.contains("telemetry test"));
        assert!(output.contains("42"));
        assert!(serde_json::from_str::<Value>(&output).is_err());
    }

    #[tokio::test]
    async fn json_access_log_has_request_context_and_omits_sensitive_data() {
        let request = Request::builder()
            .uri("/healthz?private=query-secret")
            .header("authorization", "Bearer header-secret")
            .header("x-request-id", "request-123")
            .body(Body::from("prompt-secret"))
            .expect("request should be valid");

        let (response, output) = capture_request(AppState::new(), request).await;

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get("x-request-id")
                .and_then(|value| value.to_str().ok()),
            Some("request-123")
        );
        let event = single_json_event(&output);
        assert_eq!(event["level"], "INFO");
        assert_eq!(event["message"], "request completed");
        assert_eq!(event["status"], 200);
        assert!(event["latency_ms"].is_number());
        assert_eq!(event["span"]["request_id"], "request-123");
        assert_eq!(event["span"]["method"], "GET");
        assert_eq!(event["span"]["route"], "/healthz");
        for secret in ["query-secret", "header-secret", "prompt-secret"] {
            assert!(!output.contains(secret), "log leaked {secret}: {output}");
        }
    }

    #[tokio::test]
    async fn unmatched_routes_use_a_stable_route_field() {
        let request = Request::builder()
            .uri("/not-registered?private=query-secret")
            .body(Body::empty())
            .expect("request should be valid");

        let (response, output) = capture_request(AppState::new(), request).await;

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let event = single_json_event(&output);
        assert_eq!(event["level"], "INFO");
        assert_eq!(event["status"], 404);
        assert_eq!(event["span"]["route"], "unmatched");
        assert!(!output.contains("query-secret"));
    }

    #[tokio::test]
    async fn server_errors_emit_one_error_level_completion_event() {
        let state = AppState::new();
        state.begin_shutdown();
        let request = Request::builder()
            .uri("/readyz")
            .body(Body::empty())
            .expect("request should be valid");

        let (response, output) = capture_request(state, request).await;

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let event = single_json_event(&output);
        assert_eq!(event["level"], "ERROR");
        assert_eq!(event["message"], "request completed");
        assert_eq!(event["status"], 503);
    }
}
