use sofie::db::Db;
use sofie::flags::Flags;
use sofie::prelude::*;

mod wiring;

pub use wiring::{MODULES, worker};

pub async fn app(db: Db, flags: Flags) -> Result<App> {
    wiring::app(db, flags)
}
