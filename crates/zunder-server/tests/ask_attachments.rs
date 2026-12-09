//! Attachments of structured questions: screenshots and mockups that an
//! agent shows with a question or an option, kept only until the question is
//! answered.

mod common;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use serde_json::{json, Value};
use zunder_core::ids::Id;

use common::{api_token, client_clock, mcp_err, mcp_ok, ops, Auth, TestServer};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n-not-really-a-png";
const MOCKUP: &str = "<!doctype html><details><summary>Menü</summary><p>Eintrag</p></details>";

struct Setup {
    s: TestServer,
    api: String,
    dev: String,
}

async fn setup() -> Setup {
    let s = TestServer::new().await;
    let api = api_token(&s, "claude").await;
    let area = mcp_ok(&s, &api, "create_area", json!({"name": "Arbeit"})).await;
    let area_id = area["area"]["id"].as_str().unwrap().to_owned();
    let dev = mcp_ok(
        &s,
        &api,
        "create_project",
        json!({"name": "Zunder", "area_id": area_id, "kind": "dev", "repo": "beispiel/zunder"}),
    )
    .await;
    let dev = dev["project"]["id"].as_str().unwrap().to_owned();
    Setup { s, api, dev }
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

impl Setup {
    async fn task(&self) -> String {
        let r = mcp_ok(
            &self.s,
            &self.api,
            "create_task",
            json!({"title": "Layout", "location": {"kind": "project", "id": self.dev}}),
        )
        .await;
        r["task"]["id"].as_str().unwrap().to_owned()
    }

    async fn image(&self) -> String {
        let r = mcp_ok(
            &self.s,
            &self.api,
            "upload_attachment",
            json!({"kind": "image", "data_base64": b64(PNG)}),
        )
        .await;
        assert_eq!(r["uploaded"], true, "{r}");
        r["attachment_id"].as_str().unwrap().to_owned()
    }

    async fn mockup(&self) -> String {
        let r = mcp_ok(
            &self.s,
            &self.api,
            "upload_attachment",
            json!({"kind": "mockup", "html": MOCKUP}),
        )
        .await;
        r["attachment_id"].as_str().unwrap().to_owned()
    }

    fn question(task: &str, on_question: &str, on_option: &str) -> Value {
        json!({"task_id": task, "status": "feedback", "questions": [{
            "question": "Welches Layout?",
            "attachments": [on_question],
            "options": [{"label": "Liste", "attachment": on_option}, {"label": "Raster"}],
        }]})
    }

    async fn fetch(&self, id: &str) -> common::TestResponse {
        self.s
            .get(
                &format!("/api/ask-attachments/{id}"),
                Auth::Bearer(&self.api),
            )
            .await
    }

    async fn put(&self, url_path: &str, token: &str, body: &[u8]) -> common::TestResponse {
        let req = Request::builder()
            .method(Method::PUT)
            .uri(url_path)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(body.to_vec()))
            .unwrap();
        self.s.send(req).await
    }
}

#[tokio::test]
async fn attachments_live_until_the_answer() {
    let t = setup().await;
    let task = t.task().await;
    let image = t.image().await;
    let mockup = t.mockup().await;

    // Served before they are used, with a sandbox for the mockup.
    let r = t.fetch(&image).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body, PNG);
    assert_eq!(r.header("content-type"), Some("image/png"));
    let r = t.fetch(&mockup).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.text(), MOCKUP);
    let csp = r.header("content-security-policy").unwrap();
    assert!(csp.starts_with("sandbox allow-scripts"), "{csp}");
    assert!(csp.contains("default-src 'none'"), "{csp}");
    assert_eq!(r.header("cache-control"), Some("private, no-store"));

    let r = mcp_ok(
        &t.s,
        &t.api,
        "update_task",
        Setup::question(&task, &image, &mockup),
    )
    .await;
    assert!(r["answer_wait"]["token"].is_string(), "{r}");
    let got = mcp_ok(&t.s, &t.api, "get_task", json!({"task_id": task})).await;
    let comments = got["task"]["comments"].as_array().unwrap();
    let question = comments.last().unwrap();
    assert_eq!(
        question["ask"]["questions"][0]["attachments"],
        json!([image])
    );
    assert_eq!(
        question["ask"]["questions"][0]["options"][0]["attachment"],
        json!(mockup)
    );
    let body = question["body"].as_str().unwrap();
    assert!(
        body.contains("**1. Welches Layout?** (mit Anhang)"),
        "{body}"
    );
    assert!(body.contains("- Liste (mit Anhang)"), "{body}");

    // Another change of the waiting task keeps them.
    mcp_ok(
        &t.s,
        &t.api,
        "add_comment",
        json!({"task_id": task, "body": "Noch ein Gedanke"}),
    )
    .await;
    assert_eq!(t.fetch(&image).await.status, StatusCode::OK);

    // An attachment belongs to one question only.
    let other = t.task().await;
    let (code, message) = mcp_err(
        &t.s,
        &t.api,
        "update_task",
        Setup::question(&other, &image, &t.image().await),
    )
    .await;
    assert_eq!(code, "invalid_value");
    assert!(message.contains("anderen Rückfrage"), "{message}");

    // The owner answers in the web UI: both are gone.
    let task_id = Id::parse(&task).unwrap();
    let answers = json!({"ask_comment_id": question["id"], "answers": [{"selected": ["Liste"]}]});
    let session = t.s.session().await;
    let mut clock = client_clock();
    let r =
        t.s.push(
            Auth::Web(&session),
            &ops(&mut clock, |b| {
                let id = b.add_comment(task_id, "**Welches Layout?** Liste", None);
                b.set_comment(id, "answers", answers.clone());
                b.set_task(task_id, "status", "in_progress");
            }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(t.fetch(&image).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.fetch(&mockup).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_new_question_or_leaving_feedback_releases_them() {
    let t = setup().await;
    let task = t.task().await;
    let (a, b) = (t.image().await, t.image().await);
    mcp_ok(&t.s, &t.api, "update_task", Setup::question(&task, &a, &b)).await;

    // A new question replaces the old one; its attachments go.
    let (c, d) = (t.image().await, t.mockup().await);
    mcp_ok(&t.s, &t.api, "update_task", Setup::question(&task, &c, &d)).await;
    assert_eq!(t.fetch(&a).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.fetch(&b).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.fetch(&c).await.status, StatusCode::OK);

    // Answered in the chat: the agent takes the task back.
    mcp_ok(
        &t.s,
        &t.api,
        "update_task",
        json!({"task_id": task, "status": "in_progress"}),
    )
    .await;
    assert_eq!(t.fetch(&c).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.fetch(&d).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn create_task_binds_attachments_too() {
    let t = setup().await;
    let (a, b) = (t.image().await, t.mockup().await);
    let mut args = Setup::question("x", &a, &b);
    let args = args.as_object_mut().unwrap();
    args.remove("task_id");
    args.insert("title".into(), json!("Frage"));
    args.insert("location".into(), json!({"kind": "project", "id": t.dev}));
    let r = mcp_ok(&t.s, &t.api, "create_task", Value::Object(args.clone())).await;
    let task = r["task"]["id"].as_str().unwrap().to_owned();
    assert_eq!(t.fetch(&a).await.status, StatusCode::OK);
    mcp_ok(&t.s, &t.api, "delete_task", json!({"task_id": task})).await;
    assert_eq!(t.fetch(&a).await.status, StatusCode::NOT_FOUND);
    assert_eq!(t.fetch(&b).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn upload_with_a_one_time_token() {
    let t = setup().await;
    let r = mcp_ok(&t.s, &t.api, "upload_attachment", json!({"kind": "image"})).await;
    assert_eq!(r["uploaded"], false, "{r}");
    let id = r["attachment_id"].as_str().unwrap().to_owned();
    let url = r["upload"]["url"].as_str().unwrap();
    let command = r["upload"]["command"].as_str().unwrap();
    assert!(command.contains(url), "{command}");
    assert!(command.contains("--data-binary @\"$FILE\""), "{command}");
    let token = command
        .split("Bearer ")
        .nth(1)
        .and_then(|rest| rest.split('\'').next())
        .unwrap()
        .to_owned();
    assert!(token.starts_with("zu_"), "{token}");
    let path = format!("/ask/v1/attachments/{id}");

    // Not uploaded yet: not usable in a question.
    let task = t.task().await;
    let (_, message) = mcp_err(
        &t.s,
        &t.api,
        "update_task",
        Setup::question(&task, &id, &t.image().await),
    )
    .await;
    assert!(message.contains("noch nicht hochgeladen"), "{message}");

    // Wrong content, API tokens and other attachments are refused.
    let r = t.put(&path, &token, b"plain text").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.text());
    let r = t.put(&path, &t.api, PNG).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let other = mcp_ok(&t.s, &t.api, "upload_attachment", json!({"kind": "image"})).await;
    let r = t
        .put(
            &format!(
                "/ask/v1/attachments/{}",
                other["attachment_id"].as_str().unwrap()
            ),
            &token,
            PNG,
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // Once, then the token is used up.
    let r = t.put(&path, &token, PNG).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(r.json()["uploaded"], true);
    assert_eq!(
        t.put(&path, &token, PNG).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(t.fetch(&id).await.body, PNG);

    // Unknown attachments and sessions without the owner see nothing.
    let unknown = zunder_core::ids::new_id().to_string();
    let (_, message) = mcp_err(
        &t.s,
        &t.api,
        "update_task",
        Setup::question(&task, &unknown, &id),
    )
    .await;
    assert!(message.contains("unbekannt"), "{message}");
    assert_eq!(
        t.s.get(&format!("/api/ask-attachments/{id}"), Auth::None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn inline_content_is_checked() {
    let t = setup().await;
    let cases = [
        (json!({"kind": "image", "data_base64": "%%%"}), "Base64"),
        (
            json!({"kind": "image", "html": MOCKUP}),
            "nur mit kind: mockup",
        ),
        (
            json!({"kind": "mockup", "data_base64": b64(PNG)}),
            "nur mit kind: image",
        ),
        (
            json!({"kind": "image", "data_base64": b64(b"GIF? no")}),
            "PNG, JPEG",
        ),
        (json!({"kind": "video"}), "image oder mockup"),
    ];
    for (args, fragment) in cases {
        let (_, message) = mcp_err(&t.s, &t.api, "upload_attachment", args.clone()).await;
        assert!(
            message.contains(fragment),
            "{fragment:?} not in {message:?} for {args}"
        );
    }
    // A data: URL is fine.
    let r = mcp_ok(
        &t.s,
        &t.api,
        "upload_attachment",
        json!({"kind": "image", "data_base64": format!("data:image/png;base64,{}", b64(PNG))}),
    )
    .await;
    assert_eq!(r["uploaded"], true);
}
