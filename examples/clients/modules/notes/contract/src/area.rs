use sofie::http::Visitor;

/// The notes screens compiled into Svelte components.
#[sofie::area(principal = Visitor, client = Svelte)]
pub struct Board;

/// The same screens served as HTML over the wire.
#[sofie::area(principal = Visitor)]
pub struct Desk;
