//! What an action that names no answer shows a browser.
use http::StatusCode;
use serde_json::{Value, json};
use sofie_core::Result;
use sofie_db::{Db, Outcome, ReadOnly, Reply};
use sofie_http::{App, Area, Routes, Visitor, Web};
use sofie_testing::{FakeDriver, TestServer};

const NOTES: &str = "<ul id=\"notes\"><li>{data.count} notes</li></ul>\
    {#if data.draft}<p id=\"draft\">Draft</p>{/if}";
const NOTE: &str = "<p id=\"note\">One note</p>";
const FRONT: &str = "<h1 id=\"front\">Welcome</h1>";
const FORM: &str = "application/x-www-form-urlencoded";

struct Answer(Value);

impl Outcome for Answer {
    fn reply(self) -> Result<Reply> {
        Ok(Reply::Json(self.0))
    }
}

impl ReadOnly for Answer {}

struct Desk;

impl Area for Desk {
    type Principal = Visitor;
    const NAME: &'static str = "desk";
    const PREFIX: &'static str = "/desk";
    const SIGN_IN: &'static str = "/";
}

async fn list() -> Result<Answer> {
    Ok(Answer(json!({ "count": 2, "draft": null })))
}

async fn show() -> Result<Answer> {
    Ok(Answer(json!({})))
}

async fn change() -> Result<Answer> {
    Ok(Answer(json!({ "changed": true })))
}

async fn server() -> TestServer {
    let screens = sofie_http::screens_from_sources(&[
        ("shop/web/notes", NOTES),
        ("shop/web/note", NOTE),
        ("shop/web/front", FRONT),
        ("shop/desk/orders", FRONT),
    ])
    .unwrap();
    let app = App::new(Db::new(FakeDriver::default()))
        .screens(screens)
        .area("shop", |routes: &mut Routes<Web>| {
            routes.post("/notes", change);
            routes.post("/notes/{note}/pin", change);
            routes.post("/notes/export", change).then_reply();
            routes.post("/feedback", change);
            routes.post("/desk/orders/close", change);
            routes.page("/", "front");
            routes.screen("/notes", "notes", list);
            routes.screen("/notes/{note}", "note", show);
        })
        .area("shop", |routes: &mut Routes<Desk>| {
            routes.page("/orders", "orders");
        });
    TestServer::start(app).await
}

#[tokio::test]
async fn a_form_returns_to_the_nearest_screen_at_its_path_or_above() {
    let server = server().await;
    let sent_to = async |path: &str| {
        let answer = server
            .post(path)
            .header("content-type", FORM)
            .body(String::new())
            .await;
        (answer.status, answer.header("location").to_owned())
    };

    assert_eq!(
        sent_to("/notes").await,
        (StatusCode::SEE_OTHER, "/notes".to_owned())
    );
    assert_eq!(
        sent_to("/notes/7/pin").await,
        (StatusCode::SEE_OTHER, "/notes/7".to_owned())
    );
}

#[tokio::test]
async fn the_reply_answers_json_and_an_action_with_no_screen_to_show() {
    let server = server().await;
    let changed = json!({ "changed": true });

    let asked = server.post("/notes").json(&json!({})).await;
    assert_eq!(asked.json(), changed);
    for path in ["/notes/export", "/feedback", "/desk/orders/close"] {
        let answer = server
            .post(path)
            .header("content-type", FORM)
            .body(String::new())
            .await;
        assert_eq!(
            (answer.status, answer.json()),
            (StatusCode::OK, changed.clone()),
            "{path}"
        );
    }
}

#[tokio::test]
async fn htmx_gets_the_element_it_targets_or_the_screen_afresh() {
    let server = server().await;
    let answered = async |target: &str| {
        server
            .post("/notes")
            .header("hx-request", "true")
            .header("hx-target", target)
            .header("hx-trigger", "add-note")
            .header("content-type", FORM)
            .body(String::new())
            .await
    };

    let refreshed = answered("notes").await;
    assert!(
        refreshed.body.starts_with("<ul id=\"notes\">"),
        "{}",
        refreshed.body
    );
    for target in ["add-note", "draft", "note"] {
        let answer = answered(target).await;
        assert_eq!(answer.header("hx-redirect"), "/notes", "{target}");
    }
}

#[tokio::test]
async fn a_page_needs_no_loader() {
    let server = server().await;

    let page = server.get("/").header("accept", "text/html").await;

    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("Welcome"), "{}", page.body);
}
