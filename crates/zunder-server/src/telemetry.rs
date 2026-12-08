//! Logging and OpenTelemetry tracing.
//!
//! Traces are exported over OTLP/HTTP (protobuf) only when
//! `OTEL_EXPORTER_OTLP_ENDPOINT` is set; without it nothing leaves the
//! process and the server logs as before. Spans:
//!
//! - one server span per HTTP request ([`trace_request`]), continuing the
//!   caller's trace from the W3C `traceparent` header, named after the route
//!   template (`GET /api/tasks/{id}`), never the raw path or query. It ends
//!   when the response head is ready, so SSE streams do not keep it open.
//! - one client span per outgoing HTTP request ([`SendTraced`]), which also
//!   passes the context on in `traceparent`.
//! - one span per database job on the blocking pool ([`db_span`]).
//! - one root span per background run ([`background_span`]).
//!
//! Logs are text or JSON lines (`ZUNDER_LOG_FORMAT`, JSON by default when
//! traces are exported). JSON lines carry `trace_id` and `span_id` of the
//! span they were written in.

use std::fmt;
use std::future::Future;
use std::panic::Location;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{MatchedPath, Request};
use axum::http::HeaderMap;
use axum::middleware::Next;
use axum::response::Response;
use opentelemetry::propagation::{Extractor, Injector, TextMapPropagator};
use opentelemetry::trace::{TraceContextExt, TracerProvider as _};
use opentelemetry::KeyValue;
use opentelemetry_otlp::WithExportConfig;
use opentelemetry_sdk::propagation::TraceContextPropagator;
use opentelemetry_sdk::trace::{Sampler, SdkTracerProvider};
use opentelemetry_sdk::Resource;
use tracing::dispatcher::WeakDispatch;
use tracing::field::{Empty, Field, Visit};
use tracing::{Event, Instrument, Level, Span, Subscriber};
use tracing_opentelemetry::OpenTelemetrySpanExt;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

/// Service name when `OTEL_SERVICE_NAME` is not set.
pub const DEFAULT_SERVICE_NAME: &str = "zunder";

/// Log filter when `RUST_LOG` is not set.
const DEFAULT_LOG_FILTER: &str =
    "info,opentelemetry=warn,opentelemetry_sdk=warn,opentelemetry_otlp=warn";

/// How long the shutdown waits for the last spans to be exported.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(2);

/// Settings read from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Export traces (`OTEL_EXPORTER_OTLP_ENDPOINT` is set and not empty).
    pub export: bool,
    /// `service.name` of the exported spans.
    pub service_name: String,
    /// Log JSON lines instead of text.
    pub json_logs: bool,
    /// `ZUNDER_LOG_FORMAT` had a value other than `json` or `text`.
    pub unknown_log_format: Option<String>,
}

impl Settings {
    /// Reads the settings from the process environment.
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Reads the settings through `var` (testable without touching the
    /// process environment).
    pub fn from_lookup(var: impl Fn(&str) -> Option<String>) -> Self {
        let non_empty = |key: &str| {
            var(key)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let export = non_empty("OTEL_EXPORTER_OTLP_ENDPOINT").is_some();
        let service_name =
            non_empty("OTEL_SERVICE_NAME").unwrap_or_else(|| DEFAULT_SERVICE_NAME.to_owned());
        let (json_logs, unknown_log_format) = match non_empty("ZUNDER_LOG_FORMAT")
            .map(|v| v.to_ascii_lowercase())
            .as_deref()
        {
            Some("json") => (true, None),
            Some("text") => (false, None),
            Some(other) => (export, Some(other.to_owned())),
            None => (export, None),
        };
        Self {
            export,
            service_name,
            json_logs,
            unknown_log_format,
        }
    }
}

/// Handle on the tracing setup; flushes pending spans on [`Telemetry::shutdown`].
#[must_use = "call shutdown() before exiting so pending spans are exported"]
pub struct Telemetry {
    provider: Option<SdkTracerProvider>,
}

impl Telemetry {
    /// Whether spans are exported.
    pub fn exporting(&self) -> bool {
        self.provider.is_some()
    }

    /// Exports the remaining spans (at most [`FLUSH_TIMEOUT`]) and stops the
    /// exporter. A no-op without export.
    pub async fn shutdown(self) {
        let Some(provider) = self.provider else {
            return;
        };
        let result =
            tokio::task::spawn_blocking(move || provider.shutdown_with_timeout(FLUSH_TIMEOUT))
                .await;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!(error = %e, "flushing traces failed"),
            Err(e) => tracing::warn!(error = %e, "flushing traces failed"),
        }
    }
}

/// Builds the tracer provider, or `None` without export (nothing is
/// started then). The OTLP exporter reads the endpoint, headers and
/// timeout from the standard `OTEL_EXPORTER_OTLP_*` variables.
pub fn tracer_provider(settings: &Settings) -> anyhow::Result<Option<SdkTracerProvider>> {
    if !settings.export {
        return Ok(None);
    }
    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .with_protocol(opentelemetry_otlp::Protocol::HttpBinary)
        .build()?;
    let resource = Resource::builder()
        .with_service_name(settings.service_name.clone())
        .with_attribute(KeyValue::new("service.version", env!("CARGO_PKG_VERSION")))
        .build();
    Ok(Some(
        SdkTracerProvider::builder()
            .with_sampler(Sampler::ParentBased(Box::new(Sampler::AlwaysOn)))
            .with_batch_exporter(exporter)
            .with_resource(resource)
            .build(),
    ))
}

/// Installs the global subscriber: log output (text or JSON, filtered by
/// `RUST_LOG`) and, with export, the OpenTelemetry layer for this crate's
/// spans.
pub fn init() -> Telemetry {
    let settings = Settings::from_env();
    let (provider, export_error) = match tracer_provider(&settings) {
        Ok(p) => (p, None),
        Err(e) => (None, Some(e)),
    };
    let dispatch = Arc::new(OnceLock::new());
    tracing_subscriber::registry()
        .with(log_layer(
            settings.json_logs,
            dispatch.clone(),
            std::io::stdout,
        ))
        .with(provider.as_ref().map(otel_layer))
        .init();
    let _ = dispatch.set(tracing::dispatcher::get_default(|d| d.downgrade()));
    if let Some(format) = &settings.unknown_log_format {
        tracing::warn!(%format, "ZUNDER_LOG_FORMAT unknown (json or text), using the default");
    }
    if let Some(e) = export_error {
        tracing::error!(error = %e, "OTLP exporter cannot be built, traces are not exported");
    }
    if provider.is_some() {
        tracing::info!(service = %settings.service_name, "exporting traces over OTLP");
    }
    Telemetry { provider }
}

type BoxedLayer<S> = Box<dyn Layer<S> + Send + Sync>;

/// The log output, filtered by `RUST_LOG` (default [`DEFAULT_LOG_FILTER`]).
/// `dispatch` is filled with the installed dispatcher, from which JSON lines
/// read the trace context.
fn log_layer<S, W>(json: bool, dispatch: Arc<OnceLock<WeakDispatch>>, writer: W) -> BoxedLayer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> tracing_subscriber::fmt::MakeWriter<'w> + Send + Sync + 'static,
{
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG_FILTER));
    let layer = tracing_subscriber::fmt::layer().with_writer(writer);
    if json {
        layer
            .event_format(JsonLines { dispatch })
            .with_filter(filter)
            .boxed()
    } else {
        layer.with_filter(filter).boxed()
    }
}

/// The OpenTelemetry layer, only for this crate's spans and events (not
/// for those of dependencies, nor the exporter's own).
fn otel_layer<S>(provider: &SdkTracerProvider) -> BoxedLayer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a> + Send + Sync,
{
    tracing_opentelemetry::layer()
        .with_tracer(provider.tracer("zunder-server"))
        .with_location(false)
        .with_threads(false)
        .with_filter(Targets::new().with_target("zunder_server", Level::INFO))
        .boxed()
}

// ----- spans --------------------------------------------------------------

struct HeaderExtractor<'a>(&'a HeaderMap);

impl Extractor for HeaderExtractor<'_> {
    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(|v| v.to_str().ok())
    }

    fn keys(&self) -> Vec<&str> {
        self.0.keys().map(|k| k.as_str()).collect()
    }
}

struct HeaderInjector<'a>(&'a mut HeaderMap);

impl Injector for HeaderInjector<'_> {
    fn set(&mut self, key: &str, value: String) {
        if let (Ok(name), Ok(value)) = (
            axum::http::HeaderName::from_bytes(key.as_bytes()),
            axum::http::HeaderValue::from_str(&value),
        ) {
            self.0.insert(name, value);
        }
    }
}

/// Middleware (as `Router::layer`, so after routing): one server span per
/// request, named after the route template, continuing the trace from
/// `traceparent`. Records the status code; 5xx mark the span as failed and
/// are logged. The span ends with the response head; a streamed body (SSE)
/// runs outside of it.
pub async fn trace_request(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_owned());
    let name = match &route {
        Some(route) => format!("{method} {route}"),
        None => method.to_string(),
    };
    let span = tracing::info_span!(
        "http_request",
        otel.name = %name,
        otel.kind = "server",
        http.request.method = %method,
        http.route = Empty,
        http.response.status_code = Empty,
        otel.status_code = Empty,
    );
    if let Some(route) = &route {
        span.record("http.route", route.as_str());
    }
    let parent = TraceContextPropagator::new().extract(&HeaderExtractor(request.headers()));
    if parent.span().span_context().is_valid() {
        let _ = span.set_parent(parent);
    }
    let started = Instant::now();
    let response = next.run(request).instrument(span.clone()).await;
    let status = response.status();
    span.record("http.response.status_code", status.as_u16());
    if status.is_server_error() {
        span.record("otel.status_code", "error");
        tracing::error!(
            parent: &span,
            status = status.as_u16(),
            latency_ms = started.elapsed().as_millis() as u64,
            "response failed"
        );
    }
    response
}

/// Adds an `exception` event to the current span (and marks it failed).
pub fn record_exception(error: &dyn fmt::Display) {
    let span = Span::current();
    span.add_event(
        "exception",
        vec![KeyValue::new("exception.message", format!("{error:#}"))],
    );
    span.record("otel.status_code", "error");
}

/// A span for one database job on the blocking pool, child of the current
/// span. `caller` names the call site (the app method), since the jobs are
/// closures without their own name.
pub fn db_span(caller: &'static Location<'static>) -> Span {
    tracing::info_span!(
        "db",
        otel.name = "sqlite",
        otel.kind = "client",
        db.system.name = "sqlite",
        code.file.path = caller.file(),
        code.line.number = caller.line(),
        otel.status_code = Empty,
    )
}

/// A root span for one background run (backup, push to r-worktime …),
/// independent of whatever span is current.
pub fn background_span(name: &'static str) -> Span {
    tracing::info_span!(parent: None, "background", otel.name = name, otel.kind = "internal", otel.status_code = Empty)
}

/// Sending a request with a client span and `traceparent`.
pub trait SendTraced {
    /// Like `send()`, inside a client span (method and host only: no path,
    /// query or body) that is passed on in `traceparent`.
    fn send_traced(self) -> impl Future<Output = reqwest::Result<reqwest::Response>> + Send;
}

impl SendTraced for reqwest::RequestBuilder {
    fn send_traced(self) -> impl Future<Output = reqwest::Result<reqwest::Response>> + Send {
        let (client, request) = self.build_split();
        async move {
            let mut request = request?;
            let method = request.method().clone();
            let host = request.url().host_str().unwrap_or_default().to_owned();
            let span = tracing::info_span!(
                "http_client",
                otel.name = %method,
                otel.kind = "client",
                http.request.method = %method,
                server.address = %host,
                http.response.status_code = Empty,
                otel.status_code = Empty,
            );
            let cx = span.context();
            if cx.span().span_context().is_valid() {
                TraceContextPropagator::new()
                    .inject_context(&cx, &mut HeaderInjector(request.headers_mut()));
            }
            let result = client.execute(request).instrument(span.clone()).await;
            match &result {
                Ok(response) => {
                    let status = response.status();
                    span.record("http.response.status_code", status.as_u16());
                    if status.is_server_error() {
                        span.record("otel.status_code", "error");
                    }
                }
                Err(e) => span.in_scope(|| record_exception(e)),
            }
            result
        }
    }
}

// ----- JSON log lines -----------------------------------------------------

/// One JSON object per line: `timestamp`, `level`, `target`, `message`,
/// the remaining event fields under `fields`, the current span's name under
/// `span`, and `trace_id`/`span_id` (hex) inside a traced span.
struct JsonLines {
    dispatch: Arc<OnceLock<WeakDispatch>>,
}

impl JsonLines {
    fn trace_ids(&self, id: &tracing::span::Id) -> Option<(String, String)> {
        let dispatch = self.dispatch.get()?.upgrade()?;
        let cx = tracing_opentelemetry::get_otel_context(id, &dispatch)?;
        let span = cx.span();
        let sc = span.span_context();
        sc.is_valid()
            .then(|| (sc.trace_id().to_string(), sc.span_id().to_string()))
    }
}

impl<S, N> FormatEvent<S, N> for JsonLines
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let meta = event.metadata();
        let mut line = serde_json::Map::new();
        let timestamp = time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default();
        line.insert("timestamp".into(), timestamp.into());
        line.insert("level".into(), meta.level().as_str().into());
        line.insert("target".into(), meta.target().into());
        let mut fields = JsonVisitor::default();
        event.record(&mut fields);
        if let Some(message) = fields.message {
            line.insert("message".into(), message.into());
        }
        if !fields.fields.is_empty() {
            line.insert("fields".into(), fields.fields.into());
        }
        if let Some(span) = ctx.parent_span() {
            line.insert("span".into(), span.name().into());
            if let Some((trace_id, span_id)) = self.trace_ids(&span.id()) {
                line.insert("trace_id".into(), trace_id.into());
                line.insert("span_id".into(), span_id.into());
            }
        }
        writeln!(writer, "{}", serde_json::Value::Object(line))
    }
}

#[derive(Default)]
struct JsonVisitor {
    message: Option<String>,
    fields: serde_json::Map<String, serde_json::Value>,
}

impl JsonVisitor {
    fn put(&mut self, field: &Field, value: serde_json::Value) {
        if field.name() == "message" {
            self.message = Some(match value {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            });
        } else {
            self.fields.insert(field.name().to_owned(), value);
        }
    }
}

impl Visit for JsonVisitor {
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.put(field, value.into());
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.put(field, value.into());
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.put(field, value.into());
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.put(field, value.into());
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.put(field, value.into());
    }
    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.put(field, value.to_string().into());
    }
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.put(field, format!("{value:?}").into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    fn settings(vars: &[(&str, &str)]) -> Settings {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        Settings::from_lookup(|k| vars.get(k).cloned())
    }

    #[test]
    fn without_endpoint_nothing_is_exported() {
        let s = settings(&[("OTEL_SERVICE_NAME", "x")]);
        assert!(!s.export);
        assert!(!s.json_logs);
        assert!(tracer_provider(&s).unwrap().is_none());
        // An empty value counts as unset.
        let s = settings(&[("OTEL_EXPORTER_OTLP_ENDPOINT", "  ")]);
        assert!(!s.export);
        assert!(tracer_provider(&s).unwrap().is_none());
    }

    #[test]
    fn endpoint_enables_export_and_json_logs() {
        let s = settings(&[("OTEL_EXPORTER_OTLP_ENDPOINT", "http://otel-gateway:4318")]);
        assert!(s.export);
        assert!(s.json_logs);
        assert_eq!(s.service_name, DEFAULT_SERVICE_NAME);
        let s = settings(&[
            ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://otel-gateway:4318"),
            ("OTEL_SERVICE_NAME", "zunder-test"),
            ("ZUNDER_LOG_FORMAT", "text"),
        ]);
        assert_eq!(s.service_name, "zunder-test");
        assert!(!s.json_logs);
    }

    #[test]
    fn log_format_can_be_chosen() {
        assert!(settings(&[("ZUNDER_LOG_FORMAT", "JSON")]).json_logs);
        let s = settings(&[("ZUNDER_LOG_FORMAT", "yaml")]);
        assert!(!s.json_logs);
        assert_eq!(s.unknown_log_format.as_deref(), Some("yaml"));
    }

    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Capture {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Capture {
        fn lines(&self) -> Vec<serde_json::Value> {
            String::from_utf8(self.0.lock().unwrap().clone())
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect()
        }
    }

    /// Runs `f` with JSON logs into a buffer and an OpenTelemetry layer
    /// without exporter.
    fn with_json_logs(f: impl FnOnce()) -> Vec<serde_json::Value> {
        let capture = Capture::default();
        let provider = SdkTracerProvider::builder().build();
        let cell = Arc::new(OnceLock::new());
        let writer = capture.clone();
        let subscriber = tracing_subscriber::registry()
            .with(log_layer(true, cell.clone(), move || writer.clone()))
            .with(Some(otel_layer(&provider)));
        let dispatch = tracing::Dispatch::new(subscriber);
        cell.set(dispatch.downgrade()).ok().unwrap();
        tracing::dispatcher::with_default(&dispatch, f);
        capture.lines()
    }

    #[test]
    fn json_lines_carry_the_trace_id() {
        let lines = with_json_logs(|| {
            tracing::info!(n = 1, "outside");
            let span = background_span("test.run");
            span.in_scope(|| tracing::warn!(error = "boom", "inside"));
        });
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["message"], "outside");
        assert_eq!(lines[0]["fields"]["n"], 1);
        assert!(lines[0].get("trace_id").is_none());
        assert_eq!(lines[1]["level"], "WARN");
        assert_eq!(lines[1]["span"], "background");
        let trace_id = lines[1]["trace_id"].as_str().unwrap();
        assert_eq!(trace_id.len(), 32);
        assert!(trace_id.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(lines[1]["span_id"].as_str().unwrap().len(), 16);
    }

    #[tokio::test]
    async fn requests_continue_the_callers_trace() {
        use axum::routing::get;
        use tower::ServiceExt;

        let trace_id = "4bf92f3577b34da6a3ce929d0e0e4736";
        let router = axum::Router::new()
            .route(
                "/items/{id}",
                get(|| async {
                    tracing::info!("handler");
                    "ok"
                }),
            )
            .layer(axum::middleware::from_fn(trace_request));
        let request = axum::http::Request::get("/items/42?secret=x")
            .header("traceparent", format!("00-{trace_id}-00f067aa0ba902b7-01"))
            .body(axum::body::Body::empty())
            .unwrap();
        let capture = Capture::default();
        let provider = SdkTracerProvider::builder().build();
        let cell = Arc::new(OnceLock::new());
        let writer = capture.clone();
        let subscriber = tracing_subscriber::registry()
            .with(log_layer(true, cell.clone(), move || writer.clone()))
            .with(Some(otel_layer(&provider)));
        let dispatch = tracing::Dispatch::new(subscriber);
        cell.set(dispatch.downgrade()).ok().unwrap();
        let response = {
            let _guard = tracing::dispatcher::set_default(&dispatch);
            router.oneshot(request).await.unwrap()
        };
        assert_eq!(response.status(), 200);
        let lines = capture.lines();
        let handler = lines.iter().find(|l| l["message"] == "handler").unwrap();
        assert_eq!(handler["trace_id"], trace_id);
        assert_eq!(handler["span"], "http_request");
    }
}
