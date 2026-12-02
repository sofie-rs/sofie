//! Settings per test app (decision 59): each app's configs read its own overrides.

use serde_json::json;
use sofie::config::Config;
use sofie::db::{Db, Outcome, ReadOnly, Reply};
use sofie::http::{App, Routes, Web};
use sofie::prelude::*;
use sofie::worker::Worker;

#[derive(Debug, sofie::Config)]
struct GreetingConfig {
    greeting: Option<String>,
}

struct Greeting(Option<String>);

impl Outcome for Greeting {
    fn reply(self) -> Result<Reply> {
        Ok(Reply::Json(json!(self.0)))
    }
}

impl ReadOnly for Greeting {}

async fn greeting(config: Config<GreetingConfig>) -> Result<Greeting> {
    Ok(Greeting(config.greeting.clone()))
}

async fn app(db: Db) -> Result<App> {
    sofie::config::load_in::<GreetingConfig>(&db, "env_test")?;
    Ok(App::new(db).area("env_test", |routes: &mut Routes<Web>| {
        routes.get("/greeting", greeting);
    }))
}

#[tokio::test]
async fn each_test_app_reads_its_own_settings() {
    let set = sofie_testing::with_env(&[("ENV_TEST_GREETING", Some("hello"))])
        .start(app, Worker::new)
        .await;
    let unset = sofie_testing::with_env(&[("ENV_TEST_GREETING", None)])
        .start(app, Worker::new)
        .await;

    assert_eq!(set.get("/greeting").await.json(), json!("hello"));
    assert_eq!(unset.get("/greeting").await.json(), json!(null));
}
