//! A signed-in member's own password, changed by giving the current one.

use sofie::http::{Query, Rate, Routes, Shipped};
use sofie::prelude::*;
use sofie::values::Secret;

use crate::account::Account;
use crate::signing_in::OwnSession;
use crate::{AccountArea, Password, PasswordHash, Unscoped, account_of};

const NOT_CURRENT: &str = "is not this account's password";
const CHANGED: &str = "changed";

#[derive(Input)]
pub struct PasswordChange {
    current_password: Secret<String>,
    new_password: Password,
}

/// Each principal changes only its own account's password. An account without one, signed up
/// through a provider, sets its first through a reset link instead.
pub fn routes<A: AccountArea>(routes: &mut Routes<A>) {
    let describe: sofie::http::Describe =
        |screens, key| screens.describe_form::<PasswordChange>(key, "change-password");
    routes
        .shipped(
            "/password",
            "password_change",
            (
                include_str!("screen.html"),
                include_bytes!(concat!(
                    env!("OUT_DIR"),
                    "/shipped/password_change/screen.sft"
                )),
                Some(describe),
            ),
            page,
        )
        .name("password_page");
    routes
        .post("/password", change::<A>)
        .name("change_password")
        .throttle(Rate::per_minute(10))
        .then_redirect(&format!("{}/password?{CHANGED}=true", A::PREFIX));
}

#[derive(ReadModel)]
pub struct Page {
    changed: bool,
}

async fn page(query: Query) -> Result<Page> {
    Ok(Page {
        changed: query.get(CHANGED).is_some(),
    })
}

/// Ends what a thief of the old password may have opened, as a reset does: every other
/// session, the access tokens and the unused links. Unscoped, as the sessions of the
/// impersonations the account started are its members'.
async fn change<A: AccountArea>(
    principal: Principal<A>,
    _own: OwnSession,
    chosen: PasswordChange,
    session: Session,
    unscoped: Unscoped,
    #[cfg(feature = "shield")] sign_ins: sofie::http::SignIns,
) -> Result<()> {
    let read = unscoped.0.read();
    let now = unscoped.0.clock().now();
    let mut account = Account::stored(&read, account_of(&principal)).await?;
    let current = Password::entered(chosen.current_password.expose().clone());
    let matches = current
        .check(Some(account.password_hash()))
        .await?
        .is_right();
    #[cfg(feature = "shield")]
    let matches = crate::lock::admits(&sign_ins, Some(&account), matches);
    if !matches {
        return Err(Error::invalid("current_password", NOT_CURRENT));
    }
    account.change_password(PasswordHash::new(&chosen.new_password).await?);
    let ended = crate::sessions::ending_all(&read, account.id(), session.current(), now).await?;
    #[cfg(feature = "tokens")]
    let revoked = crate::tokens::revoking(&read, account.id()).await?;
    #[cfg(not(feature = "tokens"))]
    let revoked = ();
    #[cfg(feature = "account-links")]
    let retired = crate::account_link::retiring(&read, account.id(), now).await?;
    #[cfg(not(feature = "account-links"))]
    let retired = ();
    unscoped
        .0
        .commit(&mut (account, ended, revoked, retired))
        .await
}
