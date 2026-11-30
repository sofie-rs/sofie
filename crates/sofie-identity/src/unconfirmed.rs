use sofie::db::{Condition, Outcome, Plan, Stamp};
use sofie::prelude::*;

use crate::{Account, MemberArea};

/// Signing in checks the address, so once an area needs it confirmed, what its unconfirmed
/// accounts opened before still works until this ends it.
pub struct UnconfirmedEnded {
    sessions: crate::sessions::Ended,
    #[cfg(feature = "tokens")]
    tokens: Vec<crate::tokens::AccessToken>,
}

/// Run once after `A` starts needing a confirmed address:
/// `Tasks::new().task("sofie_identity.end_unconfirmed", end_unconfirmed_task::<Member>)`.
pub async fn end_unconfirmed_task<A: MemberArea>(
    read: Read,
    clock: Clock,
) -> Result<UnconfirmedEnded> {
    if !A::VERIFIED_EMAIL {
        return Err(Error::Rule(format!(
            "the `{}` area signs in unconfirmed accounts",
            A::NAME
        )));
    }
    Ok(UnconfirmedEnded {
        sessions: crate::sessions::ending_unconfirmed(&read, A::NAME, clock.now()).await?,
        #[cfg(feature = "tokens")]
        tokens: crate::tokens::revoking_unconfirmed(&read, A::NAME).await?,
    })
}

pub(crate) fn unconfirmed() -> Condition<Account> {
    Account::VERIFIED_AT.is_null()
}

impl Outcome for UnconfirmedEnded {
    fn plan(&self, plan: &mut Plan<'_>) -> Result<()> {
        self.sessions.plan(plan)?;
        #[cfg(feature = "tokens")]
        self.tokens.plan(plan)?;
        Ok(())
    }

    fn committed(&mut self, stamp: Stamp) {
        self.sessions.committed(stamp);
        #[cfg(feature = "tokens")]
        self.tokens.committed(stamp);
    }
}
