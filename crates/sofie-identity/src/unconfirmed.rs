use sofie::db::Condition;
use sofie::prelude::*;

use crate::{Account, MemberArea, Unscoped};

/// One short transaction each, so a large area holds no locks for long.
const CHUNK: u64 = 500;

/// Signing in checks the address, so once `A` needs it confirmed, what its unconfirmed accounts
/// opened before still works until this ends it. Run once after:
/// `Tasks::new().task("sofie_identity.end_unconfirmed", end_unconfirmed_task::<Member>)`.
pub async fn end_unconfirmed_task<A: MemberArea>(unscoped: Unscoped, clock: Clock) -> Result<()> {
    if !A::VERIFIED_EMAIL {
        return Err(Error::Rule(format!(
            "the `{}` area signs in unconfirmed accounts",
            A::NAME
        )));
    }
    let db = unscoped.0;
    #[cfg(feature = "sessions")]
    end_sessions(&db, A::NAME, clock.now()).await?;
    #[cfg(not(feature = "sessions"))]
    let _ = clock;
    #[cfg(feature = "tokens")]
    revoke_tokens(&db, A::NAME).await?;
    Ok(())
}

#[cfg(feature = "sessions")]
async fn end_sessions(db: &sofie::db::Db, area: &str, now: sofie::core::Instant) -> Result<()> {
    loop {
        let mut ended = crate::sessions::ending_unconfirmed(&db.read(), area, now, CHUNK).await?;
        let more = ended.count() as u64 == CHUNK;
        db.commit(&mut ended).await?;
        if !more {
            return Ok(());
        }
    }
}

#[cfg(feature = "tokens")]
async fn revoke_tokens(db: &sofie::db::Db, area: &str) -> Result<()> {
    loop {
        let mut revoked = crate::tokens::revoking_unconfirmed(&db.read(), area, CHUNK).await?;
        let more = revoked.len() as u64 == CHUNK;
        db.commit(&mut revoked).await?;
        if !more {
            return Ok(());
        }
    }
}

pub(crate) fn unconfirmed() -> Condition<Account> {
    Account::VERIFIED_AT.is_null()
}
