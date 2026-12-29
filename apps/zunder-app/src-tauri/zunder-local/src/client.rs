//! HTTP client for the server's sync API (reqwest with rustls, so the same
//! code runs on desktop, iOS and Android without a system TLS library).

use std::future::Future;
use std::time::Duration;

use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use url::Url;
use zunder_core::ids::Id;
use zunder_core::Op;

use crate::error::{Error, Result};
use crate::store::{normalize_server_url, Remote};
use crate::wire::{ErrorBody, HistoryEntry, PullPage, PushRequest, PushResponse, ServerSnapshot};

/// Page size for `GET /api/sync/pull`.
pub const PULL_LIMIT: u32 = 1000;

/// The server side of a sync, abstracted so the sync logic can be tested
/// without HTTP.
pub trait SyncApi {
    fn snapshot(&self) -> impl Future<Output = Result<ServerSnapshot>> + Send;
    fn push(
        &self,
        client_id: &str,
        ops: &[Op],
    ) -> impl Future<Output = Result<PushResponse>> + Send;
    fn pull(&self, since: i64, limit: u32) -> impl Future<Output = Result<PullPage>> + Send;
}

/// `SyncApi` over HTTP with a bearer API token.
#[derive(Debug, Clone)]
pub struct HttpClient {
    http: reqwest::Client,
    base: Url,
    remote: Remote,
}

impl HttpClient {
    pub fn new(remote: &Remote) -> Result<Self> {
        let normalized = normalize_server_url(&remote.server_url)?;
        // A trailing slash makes `Url::join` keep a path prefix.
        let base = Url::parse(&format!("{normalized}/"))
            .map_err(|e| Error::InvalidConfig(e.to_string()))?;
        let http = build_http(&base)?;
        Ok(Self {
            http,
            base,
            remote: remote.clone(),
        })
    }

    /// The server URL and token this client was built for.
    pub fn remote(&self) -> &Remote {
        &self.remote
    }

    fn url(&self, path: &str) -> Result<Url> {
        self.base
            .join(path)
            .map_err(|e| Error::InvalidConfig(e.to_string()))
    }

    async fn send<T: DeserializeOwned>(&self, request: reqwest::RequestBuilder) -> Result<T> {
        let bytes = self.send_raw(request).await?;
        serde_json::from_slice(&bytes).map_err(|e| Error::Protocol(e.to_string()))
    }

    /// Sends with the token and returns the body of a successful answer.
    async fn send_raw(&self, request: reqwest::RequestBuilder) -> Result<Vec<u8>> {
        let response = request
            .bearer_auth(&self.remote.api_token)
            .send()
            .await
            .map_err(network)?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(Error::Unauthorized);
        }
        let bytes = response.bytes().await.map_err(network)?;
        if !status.is_success() {
            return Err(match serde_json::from_slice::<ErrorBody>(&bytes) {
                Ok(body) => Error::Server {
                    status: status.as_u16(),
                    code: body.error.code,
                    message: body.error.message,
                },
                Err(_) => Error::Server {
                    status: status.as_u16(),
                    code: "unknown".into(),
                    message: String::from_utf8_lossy(&bytes).chars().take(200).collect(),
                },
            });
        }
        Ok(bytes.to_vec())
    }
}

/// Images pasted into the web UI (contract 3, `/api/files`): the webview
/// may not load them from the server itself.
impl HttpClient {
    /// `POST /api/files` with the raw bytes; answer unchanged
    /// (`{id, url, mime, size}`). The server checks the type and size.
    pub async fn upload_file(&self, bytes: Vec<u8>) -> Result<serde_json::Value> {
        let request = self
            .http
            .post(self.url("api/files")?)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(bytes);
        self.send(request).await
    }

    /// `GET /api/files/{id}`: the image's bytes. An ID that is not a file ID
    /// (64 lowercase hex digits) never reaches the server.
    pub async fn file(&self, id: &str) -> Result<Vec<u8>> {
        if id.len() != 64 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(Error::Server {
                status: 404,
                code: "not_found".into(),
                message: "Datei nicht gefunden".into(),
            });
        }
        self.send_raw(self.http.get(self.url(&format!("api/files/{id}"))?))
            .await
    }
}

/// Attachments of structured questions (screenshots, mockups): the webview
/// may not load them from the server itself.
impl HttpClient {
    /// `GET /api/ask-attachments/{id}`: the attachment's bytes. An ID that is
    /// not a canonical ID never reaches the server.
    pub async fn ask_attachment(&self, id: &str) -> Result<Vec<u8>> {
        if zunder_core::ids::Id::parse(id).is_none() {
            return Err(Error::Server {
                status: 404,
                code: "not_found".into(),
                message: "Anhang nicht gefunden".into(),
            });
        }
        self.send_raw(
            self.http
                .get(self.url(&format!("api/ask-attachments/{id}"))?),
        )
        .await
    }
}

/// Start or stop a task's flame (`POST /api/tasks/{id}/flame/start|stop`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlameAction {
    Start,
    Stop,
}

impl FlameAction {
    fn as_str(self) -> &'static str {
        match self {
            FlameAction::Start => "start",
            FlameAction::Stop => "stop",
        }
    }
}

/// Server calls besides sync that the web UI needs inside the app. The
/// webview's CSP only allows IPC (and the server allows no CORS), so the app
/// makes them on the UI's behalf with the stored API token.
impl HttpClient {
    /// `GET /api/tasks/{id}/history`: all operations of the task in `seq`
    /// order. The server only knows operations it has received.
    pub async fn task_history(&self, task_id: Id) -> Result<Vec<HistoryEntry>> {
        let path = format!("api/tasks/{task_id}/history");
        self.send(self.http.get(self.url(&path)?)).await
    }

    /// `POST /api/tasks/{id}/flame/start|stop`. Returns the server's outcome
    /// unchanged (`{task, running, stopped_task_ids, unchanged, timing,
    /// warnings}`); the flame fields themselves arrive with the next pull.
    /// Stopping without a running flame is `Error::Server` with status 409.
    pub async fn flame(&self, task_id: Id, action: FlameAction) -> Result<serde_json::Value> {
        let path = format!("api/tasks/{task_id}/flame/{}", action.as_str());
        self.send(self.http.post(self.url(&path)?)).await
    }

    /// `GET /api/settings/focus` ("Erst für dich": day clicked away, task
    /// picked for a day), answer unchanged. Only device tokens may read it:
    /// with an API token the server answers 403, here `Error::Unsupported`
    /// (the web UI then keeps the value on the device).
    pub async fn focus_settings(&self) -> Result<serde_json::Value> {
        focus_only_for_devices(self.send(self.http.get(self.url(FOCUS_PATH)?)).await)
    }

    /// `PUT /api/settings/focus` with the web UI's update unchanged (a
    /// missing field stays, `null` removes it; the server validates).
    pub async fn update_focus_settings(
        &self,
        update: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let request = self.http.put(self.url(FOCUS_PATH)?).json(update);
        focus_only_for_devices(self.send(request).await)
    }
}

/// Jev's proposals (contract 4.5): the web UI asks on its own when an open
/// task's weight, for whom or place is still empty.
impl HttpClient {
    /// `GET /api/jev`: whether Jev is set up on the server, answer unchanged.
    pub async fn jev_status(&self) -> Result<serde_json::Value> {
        self.send(self.http.get(self.url("api/jev")?)).await
    }

    /// `GET /api/tasks/{id}/suggestion`: the stored proposal or `null`.
    pub async fn task_suggestion(&self, task_id: Id) -> Result<serde_json::Value> {
        let path = format!("api/tasks/{task_id}/suggestion");
        self.send(self.http.get(self.url(&path)?)).await
    }

    /// `POST /api/tasks/{id}/suggestion`: asks Jev and returns the stored
    /// proposal. A task Jev may not see (private area, dev project, closed,
    /// subtask) or a server without a key (409), or an API token instead of
    /// a device token (403), is `Error::Unsupported`: the web UI then stays
    /// quiet instead of reporting an error.
    pub async fn suggest_task(&self, task_id: Id) -> Result<serde_json::Value> {
        let path = format!("api/tasks/{task_id}/suggestion");
        match self.send(self.http.post(self.url(&path)?)).await {
            Err(Error::Server {
                status: 403 | 409,
                message,
                ..
            }) => Err(Error::Unsupported(message)),
            other => other,
        }
    }
}

/// Status of linked pull requests.
impl HttpClient {
    /// `POST /api/pr-status` with the PR links the web UI shows, answer
    /// unchanged (`{configured, statuses}`). A server that does not know
    /// the endpoint yet (404) is `Error::Unsupported`: the UI then shows
    /// plain links.
    pub async fn pr_status(&self, urls: &[String]) -> Result<serde_json::Value> {
        let request = self
            .http
            .post(self.url("api/pr-status")?)
            .json(&serde_json::json!({ "urls": urls }));
        match self.send(request).await {
            Err(Error::Server {
                status: 404,
                message,
                ..
            }) => Err(Error::Unsupported(message)),
            other => other,
        }
    }
}

/// Timing hours per goal (ZUN-66).
impl HttpClient {
    /// `GET /api/goal-hours[?week=JJJJ-Www]`, answer unchanged
    /// (`{week, status, goals, message?}`). A server that does not know the
    /// endpoint yet (404) is `Error::Unsupported`: the UI then shows no hours.
    pub async fn goal_hours(&self, week: Option<&str>) -> Result<serde_json::Value> {
        let mut url = self.url("api/goal-hours")?;
        if let Some(week) = week {
            url.query_pairs_mut().append_pair("week", week);
        }
        match self.send(self.http.get(url)).await {
            Err(Error::Server {
                status: 404,
                message,
                ..
            }) => Err(Error::Unsupported(message)),
            other => other,
        }
    }
}

/// r-worktime minutes per day for the logbook (ZUN-67).
impl HttpClient {
    /// `GET /api/day-hours?from&to` (days `JJJJ-MM-TT`), answer unchanged
    /// (`{status, days, message?}`). A server without the endpoint (404)
    /// is `Error::Unsupported`: the logbook then shows no minutes.
    pub async fn day_hours(&self, from: &str, to: &str) -> Result<serde_json::Value> {
        let mut url = self.url("api/day-hours")?;
        url.query_pairs_mut()
            .append_pair("from", from)
            .append_pair("to", to);
        match self.send(self.http.get(url)).await {
            Err(Error::Server {
                status: 404,
                message,
                ..
            }) => Err(Error::Unsupported(message)),
            other => other,
        }
    }
}

/// Fokus der Woche from Laterne (VCP-166).
impl HttpClient {
    /// `GET /api/week-focus`, answer unchanged (`{week, text, url,
    /// updated_at}` or `null`). A server that does not know the endpoint yet
    /// (404) is `Error::Unsupported`: Heute then shows no line.
    pub async fn week_focus(&self) -> Result<serde_json::Value> {
        match self.send(self.http.get(self.url("api/week-focus")?)).await {
            Err(Error::Server {
                status: 404,
                message,
                ..
            }) => Err(Error::Unsupported(message)),
            other => other,
        }
    }
}

/// Claude's proposals over MCP (ZUN-74).
impl HttpClient {
    /// `GET /api/tasks/{id}/proposals`, answer unchanged (`{goal}`). A
    /// server that does not know the endpoint yet (404) is
    /// `Error::Unsupported`: the detail then shows no hint.
    pub async fn task_proposals(&self, task_id: Id) -> Result<serde_json::Value> {
        let path = format!("api/tasks/{task_id}/proposals");
        unsupported_on_404(self.send(self.http.get(self.url(&path)?)).await)
    }

    /// `GET /api/today/proposals?date=JJJJ-MM-TT`, answer unchanged
    /// (`{date, min_confidence, entries}`); 404 is `Error::Unsupported`.
    pub async fn day_proposals(&self, date: &str) -> Result<serde_json::Value> {
        let mut url = self.url("api/today/proposals")?;
        url.query_pairs_mut().append_pair("date", date);
        unsupported_on_404(self.send(self.http.get(url)).await)
    }
}

fn unsupported_on_404(result: Result<serde_json::Value>) -> Result<serde_json::Value> {
    match result {
        Err(Error::Server {
            status: 404,
            message,
            ..
        }) => Err(Error::Unsupported(message)),
        other => other,
    }
}

const FOCUS_PATH: &str = "api/settings/focus";

fn focus_only_for_devices(result: Result<serde_json::Value>) -> Result<serde_json::Value> {
    match result {
        Err(Error::Server { status: 403, .. }) => Err(Error::Unsupported(
            "„Erst für dich“ gleicht die App nur mit einer Anmeldung im Browser ab, nicht mit einem API-Token.".into(),
        )),
        other => other,
    }
}

/// The reqwest client for a server (also used by the login).
pub(crate) fn build_http(base: &Url) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("zunder-app/", env!("CARGO_PKG_VERSION")))
        // No redirect from https down to plain http.
        .https_only(base.scheme() == "https")
        .build()
        .map_err(|e| Error::Network(e.to_string()))
}

fn network(e: reqwest::Error) -> Error {
    Error::Network(e.to_string())
}

impl SyncApi for HttpClient {
    async fn snapshot(&self) -> Result<ServerSnapshot> {
        self.send(self.http.get(self.url("api/snapshot")?)).await
    }

    async fn push(&self, client_id: &str, ops: &[Op]) -> Result<PushResponse> {
        let body = PushRequest { client_id, ops };
        self.send(self.http.post(self.url("api/sync/push")?).json(&body))
            .await
    }

    async fn pull(&self, since: i64, limit: u32) -> Result<PullPage> {
        let mut url = self.url("api/sync/pull")?;
        url.query_pairs_mut()
            .append_pair("since", &since.to_string())
            .append_pair("limit", &limit.to_string());
        self.send(self.http.get(url)).await
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    use super::*;

    /// A request as the canned server saw it.
    #[derive(Debug)]
    struct Seen {
        request_line: String,
        authorization: Option<String>,
    }

    /// Answers the next `responses.len()` requests with the given status and
    /// JSON body, in order, and reports each request.
    fn canned(responses: Vec<(u16, &'static str)>) -> (String, mpsc::Receiver<Seen>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/zunder", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (status, body) in responses {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap();
                let mut authorization = None;
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let line = line.trim_end();
                    if line.is_empty() {
                        break;
                    }
                    let (name, value) = line.split_once(':').unwrap();
                    match name.to_ascii_lowercase().as_str() {
                        "authorization" => authorization = Some(value.trim().to_string()),
                        "content-length" => length = value.trim().parse().unwrap(),
                        _ => {}
                    }
                }
                let mut body_in = vec![0; length];
                reader.read_exact(&mut body_in).unwrap();
                tx.send(Seen {
                    request_line: request_line.trim_end().to_string(),
                    authorization,
                })
                .unwrap();
                let mut stream = reader.into_inner();
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (url, rx)
    }

    fn client(url: &str) -> HttpClient {
        HttpClient::new(&Remote {
            server_url: url.into(),
            api_token: "zt_secret".into(),
        })
        .unwrap()
    }

    const TASK: &str = "tz4a98xxat96iws9zmbrgj3a";

    #[tokio::test]
    async fn task_history_sends_the_token_and_parses_entries() {
        let body = r#"[{"seq":7,"op":{"op_id":"0192f0a0-0000-7000-8000-0000000000aa","entity":"task","entity_id":"tz4a98xxat96iws9zmbrgj3a","field":"title","value":"Zahnarzt","hlc":"1760000000000:00000:web-abc"},"source":"api:app","received_at":"2026-10-11T08:00:00Z"}]"#;
        let (url, seen) = canned(vec![(200, body)]);
        let entries = client(&url)
            .task_history(TASK.parse().unwrap())
            .await
            .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].seq, 7);
        assert_eq!(entries[0].source, "api:app");
        assert_eq!(entries[0].op.field, "title");
        let request = seen.recv().unwrap();
        assert_eq!(
            request.request_line,
            format!("GET /zunder/api/tasks/{TASK}/history HTTP/1.1")
        );
        assert_eq!(request.authorization.as_deref(), Some("Bearer zt_secret"));
    }

    #[tokio::test]
    async fn flame_posts_and_maps_errors() {
        let (url, seen) = canned(vec![
            (200, r#"{"running":true,"unchanged":false}"#),
            (
                409,
                r#"{"error":{"code":"conflict","message":"Keine laufende Flamme"}}"#,
            ),
            (401, r#"{"error":{"code":"unauthorized","message":"nope"}}"#),
        ]);
        let client = client(&url);
        let id: Id = TASK.parse().unwrap();

        let outcome = client.flame(id, FlameAction::Start).await.unwrap();
        assert_eq!(outcome["running"], true);
        assert_eq!(
            seen.recv().unwrap().request_line,
            format!("POST /zunder/api/tasks/{TASK}/flame/start HTTP/1.1")
        );

        let err = client.flame(id, FlameAction::Stop).await.unwrap_err();
        assert!(
            matches!(&err, Error::Server { status: 409, code, .. } if code == "conflict"),
            "{err:?}"
        );
        assert_eq!(
            err.to_string(),
            "Server-Fehler (409): Keine laufende Flamme"
        );
        assert_eq!(
            seen.recv().unwrap().request_line,
            format!("POST /zunder/api/tasks/{TASK}/flame/stop HTTP/1.1")
        );

        let err = client.flame(id, FlameAction::Stop).await.unwrap_err();
        assert_eq!(err.code(), "unauthorized");
    }

    #[tokio::test]
    async fn files_upload_and_download_with_the_token() {
        let id = "ab".repeat(32);
        let (url, seen) = canned(vec![
            (
                201,
                r#"{"id":"x","url":"/api/files/x","mime":"image/png","size":3}"#,
            ),
            (200, "raw"),
        ]);
        let client = client(&url);

        let info = client.upload_file(b"png".to_vec()).await.unwrap();
        assert_eq!(info["mime"], "image/png");
        let request = seen.recv().unwrap();
        assert_eq!(request.request_line, "POST /zunder/api/files HTTP/1.1");
        assert_eq!(request.authorization.as_deref(), Some("Bearer zt_secret"));

        assert_eq!(client.file(&id).await.unwrap(), b"raw");
        assert_eq!(
            seen.recv().unwrap().request_line,
            format!("GET /zunder/api/files/{id} HTTP/1.1")
        );

        // Anything else never reaches the server.
        let err = client.file("../tokens").await.unwrap_err();
        assert!(matches!(err, Error::Server { status: 404, .. }), "{err:?}");
    }

    #[tokio::test]
    async fn ask_attachments_download_with_the_token() {
        let id = "a77ach00000000000000000a";
        let (url, seen) = canned(vec![(200, "<p>Mockup</p>")]);
        let client = client(&url);
        assert_eq!(client.ask_attachment(id).await.unwrap(), b"<p>Mockup</p>");
        let request = seen.recv().unwrap();
        assert_eq!(
            request.request_line,
            format!("GET /zunder/api/ask-attachments/{id} HTTP/1.1")
        );
        assert_eq!(request.authorization.as_deref(), Some("Bearer zt_secret"));
        let err = client.ask_attachment("../tokens").await.unwrap_err();
        assert!(matches!(err, Error::Server { status: 404, .. }), "{err:?}");
    }

    #[tokio::test]
    async fn focus_settings_pass_through_and_403_is_unsupported() {
        let settings = r#"{"dismissed_on":"2026-10-18","chosen":null}"#;
        let (url, seen) = canned(vec![
            (200, settings),
            (200, settings),
            (
                403,
                r#"{"error":{"code":"forbidden","message":"nur Browser"}}"#,
            ),
        ]);
        let client = client(&url);

        let got = client.focus_settings().await.unwrap();
        assert_eq!(got["dismissed_on"], "2026-10-18");
        let request = seen.recv().unwrap();
        assert_eq!(
            request.request_line,
            "GET /zunder/api/settings/focus HTTP/1.1"
        );
        assert_eq!(request.authorization.as_deref(), Some("Bearer zt_secret"));

        let update = serde_json::json!({"dismissed_on": "2026-10-18"});
        let got = client.update_focus_settings(&update).await.unwrap();
        assert_eq!(got["chosen"], serde_json::Value::Null);
        assert_eq!(
            seen.recv().unwrap().request_line,
            "PUT /zunder/api/settings/focus HTTP/1.1"
        );

        // An API token instead of a device token: stays on the device.
        let err = client.focus_settings().await.unwrap_err();
        assert_eq!(err.code(), "unsupported", "{err:?}");
    }

    #[tokio::test]
    async fn suggestions_pass_through_and_409_is_unsupported() {
        let proposal = r#"{"task_id":"x","weight":"glut","auto":["weight"]}"#;
        let (url, seen) = canned(vec![
            (
                200,
                r#"{"configured":true,"auto_apply_min_probability":0.9}"#,
            ),
            (200, "null"),
            (200, proposal),
            (
                409,
                r#"{"error":{"code":"conflict","message":"privater Bereich"}}"#,
            ),
        ]);
        let client = client(&url);
        let id = Id::new();

        let got = client.jev_status().await.unwrap();
        assert_eq!(got["configured"], true);
        assert_eq!(
            seen.recv().unwrap().request_line,
            "GET /zunder/api/jev HTTP/1.1"
        );

        let got = client.task_suggestion(id).await.unwrap();
        assert!(got.is_null());
        assert_eq!(
            seen.recv().unwrap().request_line,
            format!("GET /zunder/api/tasks/{id}/suggestion HTTP/1.1")
        );

        let got = client.suggest_task(id).await.unwrap();
        assert_eq!(got["auto"][0], "weight");
        let request = seen.recv().unwrap();
        assert_eq!(
            request.request_line,
            format!("POST /zunder/api/tasks/{id}/suggestion HTTP/1.1")
        );
        assert_eq!(request.authorization.as_deref(), Some("Bearer zt_secret"));

        let err = client.suggest_task(id).await.unwrap_err();
        assert_eq!(err.code(), "unsupported", "{err:?}");
        assert_eq!(err.to_string(), "privater Bereich");
    }

    #[tokio::test]
    async fn pr_status_passes_through_and_404_is_unsupported() {
        let (url, seen) = canned(vec![
            (200, r#"{"configured":true,"statuses":{"u":null}}"#),
            (
                404,
                r#"{"error":{"code":"not_found","message":"unbekannt"}}"#,
            ),
        ]);
        let client = client(&url);
        let urls = vec!["u".to_string()];

        let got = client.pr_status(&urls).await.unwrap();
        assert_eq!(got["configured"], true);
        let request = seen.recv().unwrap();
        assert_eq!(request.request_line, "POST /zunder/api/pr-status HTTP/1.1");
        assert_eq!(request.authorization.as_deref(), Some("Bearer zt_secret"));

        let err = client.pr_status(&urls).await.unwrap_err();
        assert_eq!(err.code(), "unsupported", "{err:?}");
    }

    #[tokio::test]
    async fn goal_hours_passes_through_and_404_is_unsupported() {
        let (url, seen) = canned(vec![
            (
                200,
                r#"{"week":"2026-W48","status":"ok","goals":{"g":210}}"#,
            ),
            (
                404,
                r#"{"error":{"code":"not_found","message":"unbekannt"}}"#,
            ),
        ]);
        let client = client(&url);

        let got = client.goal_hours(Some("2026-W48")).await.unwrap();
        assert_eq!(got["goals"]["g"], 210);
        let request = seen.recv().unwrap();
        assert_eq!(
            request.request_line,
            "GET /zunder/api/goal-hours?week=2026-W48 HTTP/1.1"
        );
        assert_eq!(request.authorization.as_deref(), Some("Bearer zt_secret"));

        let err = client.goal_hours(None).await.unwrap_err();
        assert_eq!(err.code(), "unsupported", "{err:?}");
        let request = seen.recv().unwrap();
        assert_eq!(request.request_line, "GET /zunder/api/goal-hours HTTP/1.1");
    }

    #[tokio::test]
    async fn day_hours_passes_through_and_404_is_unsupported() {
        let (url, seen) = canned(vec![
            (200, r#"{"status":"ok","days":{"2026-12-28":90}}"#),
            (
                404,
                r#"{"error":{"code":"not_found","message":"unbekannt"}}"#,
            ),
        ]);
        let client = client(&url);

        let got = client.day_hours("2026-12-16", "2026-12-29").await.unwrap();
        assert_eq!(got["days"]["2026-12-28"], 90);
        let request = seen.recv().unwrap();
        assert_eq!(
            request.request_line,
            "GET /zunder/api/day-hours?from=2026-12-16&to=2026-12-29 HTTP/1.1"
        );
        assert_eq!(request.authorization.as_deref(), Some("Bearer zt_secret"));

        let err = client
            .day_hours("2026-12-16", "2026-12-29")
            .await
            .unwrap_err();
        assert_eq!(err.code(), "unsupported", "{err:?}");
    }

    #[tokio::test]
    async fn week_focus_passes_through_and_404_is_unsupported() {
        let (url, seen) = canned(vec![
            (
                200,
                r#"{"week":"2026-W52","text":"Workshop","url":null,"updated_at":"2026-12-23T08:00:00Z"}"#,
            ),
            (200, "null"),
            (
                404,
                r#"{"error":{"code":"not_found","message":"unbekannt"}}"#,
            ),
        ]);
        let client = client(&url);

        let got = client.week_focus().await.unwrap();
        assert_eq!(got["text"], "Workshop");
        let request = seen.recv().unwrap();
        assert_eq!(request.request_line, "GET /zunder/api/week-focus HTTP/1.1");
        assert_eq!(request.authorization.as_deref(), Some("Bearer zt_secret"));

        assert!(client.week_focus().await.unwrap().is_null());
        seen.recv().unwrap();

        let err = client.week_focus().await.unwrap_err();
        assert_eq!(err.code(), "unsupported", "{err:?}");
    }

    #[tokio::test]
    async fn proposals_pass_through_and_404_is_unsupported() {
        let (url, seen) = canned(vec![
            (200, r#"{"goal":null}"#),
            (
                200,
                r#"{"date":"2026-12-29","min_confidence":0.9,"entries":[]}"#,
            ),
            (
                404,
                r#"{"error":{"code":"not_found","message":"unbekannt"}}"#,
            ),
        ]);
        let client = client(&url);
        let id = Id::new();

        let got = client.task_proposals(id).await.unwrap();
        assert!(got["goal"].is_null());
        assert_eq!(
            seen.recv().unwrap().request_line,
            format!("GET /zunder/api/tasks/{id}/proposals HTTP/1.1")
        );

        let got = client.day_proposals("2026-12-29").await.unwrap();
        assert_eq!(got["min_confidence"], 0.9);
        assert_eq!(
            seen.recv().unwrap().request_line,
            "GET /zunder/api/today/proposals?date=2026-12-29 HTTP/1.1"
        );

        let err = client.day_proposals("2026-12-29").await.unwrap_err();
        assert_eq!(err.code(), "unsupported", "{err:?}");
    }

    #[tokio::test]
    async fn unreachable_server_is_a_network_error() {
        // Bind and drop: nothing listens on this port any more.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let err = client(&format!("http://127.0.0.1:{port}"))
            .task_history(TASK.parse().unwrap())
            .await
            .unwrap_err();
        assert!(err.is_network(), "{err:?}");
    }

    #[test]
    fn urls_keep_a_path_prefix() {
        let client = HttpClient::new(&Remote {
            server_url: "https://example.org/zunder/".into(),
            api_token: "zt_x".into(),
        })
        .unwrap();
        assert_eq!(
            client.url("api/sync/push").unwrap().as_str(),
            "https://example.org/zunder/api/sync/push"
        );
        let root = HttpClient::new(&Remote {
            server_url: "http://localhost:8080".into(),
            api_token: "zt_x".into(),
        })
        .unwrap();
        assert_eq!(
            root.url("api/snapshot").unwrap().as_str(),
            "http://localhost:8080/api/snapshot"
        );
    }
}
