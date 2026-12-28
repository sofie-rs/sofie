use sofie_identity::Account;

/// Shoppers with an account, each on their own orders.
#[sofie::area(principal = Account, prefix = "/account", sign_in = "/sign-in", sign_up = "/sign-up")]
pub struct Customer;
