#![cfg(feature = "password-change")]

use serde_json::json;
use sofie::db::Db;
use sofie::http::{Shield, ShieldMode};
use sofie::prelude::*;
use sofie_identity::Memberships;
use sofie_testing::{TestApp, TestResponse, TestSession};
use support::{Member, PASSWORD, joined};

mod support;

const NEW_PASSWORD: &str = "a brand new passphrase";
const EMAIL: &str = "ada@example.com";

async fn started() -> TestApp {
    sofie_testing::start(
        |db: Db| async move {
            db.schema().migrate(&[sofie_identity::migrations()]).await?;
            let mut screens = sofie::http::Screens::default();
            screens.add_builtin(sofie_identity::module(&[]).screens)?;
            screens.describe_forms(sofie_identity::FORMS)?;
            Ok(App::new(db)
                .screens(screens)
                .membership(Memberships)
                .serving(|serving| serving.shield(Shield::new(ShieldMode::Enforce)))
                .area::<Web>("sofie_identity", sofie_identity::routes::<Member>)
                .area::<Member>(
                    "sofie_identity",
                    sofie_identity::password_change::routes::<Member>,
                ))
        },
        |db| sofie_identity::worker(sofie::worker::Worker::new(db)),
    )
    .await
}

async fn sign_in(app: &TestApp, password: &str) -> TestResponse {
    app.post("/sign-in")
        .json(&json!({ "email": EMAIL, "password": password }))
        .await
}

async fn change(app: &TestApp, session: &TestSession, current: &str, new: &str) -> TestResponse {
    app.post("/account/password")
        .session(session)
        .accept_json()
        .json(&json!({ "current_password": current, "new_password": new }))
        .await
}

async fn page_status(app: &TestApp, session: &TestSession) -> u16 {
    app.get("/account/password")
        .session(session)
        .accept_json()
        .await
        .status
        .as_u16()
}

#[tokio::test]
async fn a_member_changes_its_password_and_stays_signed_in_only_here() {
    let app = started().await;
    let (_, here) = joined::<Member>(&app, EMAIL).await;
    let elsewhere = sign_in(&app, PASSWORD).await.session().unwrap();
    assert_eq!(page_status(&app, &elsewhere).await, 200);

    change(&app, &here, PASSWORD, NEW_PASSWORD)
        .await
        .assert_ok();

    assert_eq!(page_status(&app, &here).await, 200);
    assert_eq!(page_status(&app, &elsewhere).await, 401);
    assert_eq!(sign_in(&app, PASSWORD).await.status, 422);
    assert!(sign_in(&app, NEW_PASSWORD).await.session().is_some());
}

#[tokio::test]
async fn a_wrong_current_password_or_a_short_new_one_changes_nothing() {
    let app = started().await;
    let (_, session) = joined::<Member>(&app, EMAIL).await;

    let wrong = change(&app, &session, "not the password", NEW_PASSWORD).await;
    assert_eq!(wrong.status, 422, "{}", wrong.body);
    assert!(wrong.body.contains("current_password"), "{}", wrong.body);
    let short = change(&app, &session, PASSWORD, "short").await;
    assert_eq!(short.status, 422, "{}", short.body);
    assert!(short.body.contains("new_password"), "{}", short.body);

    assert!(sign_in(&app, PASSWORD).await.session().is_some());
}

/// So a session taken over cannot be used to guess the password.
#[tokio::test]
async fn wrong_current_passwords_are_throttled() {
    let app = started().await;
    let (_, session) = joined::<Member>(&app, EMAIL).await;

    let mut statuses = Vec::new();
    for _ in 0..11 {
        let refused = change(&app, &session, "not the password", NEW_PASSWORD).await;
        statuses.push(refused.status.as_u16());
    }

    assert_eq!(statuses[..10], [422; 10]);
    assert_eq!(statuses[10], 429);
}

#[tokio::test]
async fn the_page_asks_for_both_passwords_and_says_when_they_changed() {
    let app = started().await;
    let (_, session) = joined::<Member>(&app, EMAIL).await;

    let page = app.get("/account/password").session(&session).await;
    page.assert_ok();
    assert!(
        page.body.contains("name=\"current_password\""),
        "{}",
        page.body
    );
    assert!(page.body.contains("name=\"new_password\""), "{}", page.body);
    assert!(
        !page.body.contains("Your password is changed"),
        "{}",
        page.body
    );
    let changed = app
        .post("/account/password")
        .session(&session)
        .form(&[
            ("current_password", PASSWORD),
            ("new_password", NEW_PASSWORD),
        ])
        .await;
    assert_eq!(changed.status, 303, "{}", changed.body);

    let shown = app.get(changed.header("location")).session(&session).await;

    shown.assert_ok();
    assert!(
        shown.body.contains("Your password is changed"),
        "{}",
        shown.body
    );
}

#[cfg(feature = "tokens")]
#[tokio::test]
async fn changing_the_password_revokes_the_account_s_access_tokens() {
    let app = started().await;
    let (account, session) = joined::<Member>(&app, EMAIL).await;
    let read = app.db().read();
    let in_a_day = app
        .db()
        .clock()
        .now()
        .checked_add(std::time::Duration::from_hours(24))
        .unwrap();
    let mut issued =
        sofie_identity::tokens::issue::<Member>(&read, account, &["shop.order.*.read"], in_a_day)
            .await
            .unwrap();
    app.db().commit(&mut issued).await.unwrap();

    change(&app, &session, PASSWORD, NEW_PASSWORD)
        .await
        .assert_ok();

    let live = app
        .query(
            "SELECT id FROM sofie_identity.access_token WHERE deleted_at IS NULL",
            &[],
        )
        .await;
    assert!(live.is_empty(), "{live:?}");
}

#[cfg(feature = "sign-in-links")]
#[tokio::test]
async fn changing_the_password_retires_a_link_mailed_before_it() {
    let app = started().await;
    let (_, session) = joined::<Member>(&app, EMAIL).await;
    app.post("/account/sign-in-link")
        .json(&json!({ "email": EMAIL }))
        .await
        .assert_ok();
    app.drain().await;

    change(&app, &session, PASSWORD, NEW_PASSWORD)
        .await
        .assert_ok();

    let unused = app
        .query(
            "SELECT id FROM sofie_identity.account_link WHERE used_at IS NULL",
            &[],
        )
        .await;
    assert!(unused.is_empty(), "{unused:?}");
}
