//! A module's own cookies (decision 58) and the one-time flash (decision 63).

use std::time::Duration;

use http::StatusCode;
use serde_json::json;
use sofie_core::{Error, Result};
use sofie_db::{Db, Outcome, ReadOnly, Reply};
use sofie_http::{App, AppCookie, Cookies, Module, Reading, Routes, Web};
use sofie_testing::{FakeDriver, TestServer};

const DAY: Duration = Duration::from_hours(24);

struct Consent(Option<String>);

impl Outcome for Consent {
    fn reply(self) -> Result<Reply> {
        Ok(Reply::Json(json!(self.0)))
    }
}

impl ReadOnly for Consent {}

async fn show_consent(cookies: Cookies<Reading>) -> Result<Consent> {
    cookies.get("consent").map(Consent)
}

async fn give_consent(cookies: Cookies) -> Result<()> {
    cookies.set("consent", "analytics")
}

async fn give_consent_then_fail(cookies: Cookies) -> Result<()> {
    cookies.set("consent", "analytics")?;
    Err(Error::invalid("consent", "is refused"))
}

async fn keep_a_cart(cookies: Cookies) -> Result<()> {
    cookies.set("cart", "3 items")
}

fn routes(routes: &mut Routes<Web>) {
    routes.get("/consent", show_consent);
    routes.post("/consent", give_consent);
    routes.post("/consent/refused", give_consent_then_fail);
    routes.post("/cart", keep_a_cart);
}

fn app() -> App {
    const PREFERENCES: Module = Module {
        cookies: &[AppCookie::new("consent", DAY)],
        ..Module::new("preferences")
    };
    App::new(Db::new(FakeDriver::default()))
        .modules(&[PREFERENCES])
        .area("preferences", routes)
}

fn first_pair(set_cookie: &str) -> String {
    set_cookie.split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn a_cookie_an_action_sets_is_sealed_and_read_back() {
    let server = TestServer::start(app()).await;

    let given = server
        .post("/consent")
        .header("sec-fetch-site", "same-origin")
        .accept_json()
        .await;
    let cookie = first_pair(given.header("set-cookie"));
    let read = server.get("/consent").header("cookie", &cookie).await;

    assert_eq!(given.status, StatusCode::NO_CONTENT, "{}", given.body);
    assert!(
        cookie.starts_with("__Host-sofie-preferences.consent="),
        "{cookie}"
    );
    assert!(
        !cookie.contains("analytics"),
        "the value is sealed: {cookie}"
    );
    assert_eq!(read.json(), json!("analytics"));
}

#[tokio::test]
async fn a_forged_or_moved_value_reads_as_none() {
    let server = TestServer::start(app()).await;

    let read = server
        .get("/consent")
        .header("cookie", "__Host-sofie-preferences.consent=analytics")
        .await;

    assert_eq!(read.json(), json!(null));
}

#[tokio::test]
async fn a_refused_action_sets_no_cookie_and_an_undeclared_name_fails() {
    let server = TestServer::start(app()).await;

    let refused = server
        .post("/consent/refused")
        .header("sec-fetch-site", "same-origin")
        .accept_json()
        .await;
    let undeclared = server
        .post("/cart")
        .header("sec-fetch-site", "same-origin")
        .accept_json()
        .await;

    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.header("set-cookie"), "");
    assert_eq!(undeclared.status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[cfg(feature = "engine")]
mod flash {
    use sofie_http::Flash;

    use super::*;

    async fn show_notes() -> Result<Consent> {
        Ok(Consent(None))
    }

    async fn save_note(flash: Flash) -> Result<()> {
        flash.set("Saved.");
        Ok(())
    }

    fn app() -> App {
        let screens = sofie_http::screens_from_sources(&[("notes/web/notes", "<p>Notes</p>")]);
        App::new(Db::new(FakeDriver::default()))
            .screens(screens.unwrap())
            .area("notes", |routes: &mut Routes<Web>| {
                routes.screen("/notes", "notes", show_notes);
                routes.post("/notes", save_note).then_redirect("/notes");
            })
    }

    #[tokio::test]
    async fn the_next_page_shows_an_action_s_flash_once() {
        let server = TestServer::start(app()).await;

        let saved = server.post("/notes").form(&[]).await;
        let flash = first_pair(saved.header("set-cookie"));
        let shown = server.get("/notes").header("cookie", &flash).await;
        let cleared = first_pair(shown.header("set-cookie"));

        assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
        assert!(flash.starts_with("__Host-sofie-flash="), "{flash}");
        assert!(shown.body.contains("Saved."), "{}", shown.body);
        assert_eq!(shown.header("cache-control"), "no-store");
        assert_eq!(cleared, "__Host-sofie-flash=");
    }
}
