//! A status written on its enum: where a record starts, and the actions that move it.
#![cfg(feature = "factories")]

use sofie::core::{Error, Result};
use sofie::db::{Aggregate, Create, Id, Meta};
use sofie::{Aggregate, Enum, Event};

#[derive(Debug, Clone, Copy, Default, PartialEq, Enum)]
enum TicketStatus {
    #[default]
    #[to(Closed, action = close, raises = TicketClosed)]
    #[to(Merged)]
    Open,
    #[to(Closed)]
    Merged,
    #[to(Open, action = reopen)]
    Closed,
}

#[derive(Debug, Aggregate)]
struct Ticket {
    meta: Meta,
    #[owner]
    holder: Id<Ticket>,
    title: String,
    #[state]
    status: TicketStatus,
}

#[derive(Debug, Event)]
struct TicketClosed {
    title: String,
}

impl From<&Ticket> for TicketClosed {
    fn from(ticket: &Ticket) -> Self {
        Self {
            title: ticket.title.clone(),
        }
    }
}

fn ticket() -> Ticket {
    let input = CreateTicket {
        title: "Printer".to_owned(),
    };
    Ticket::create(input, Id::from_uuid(sofie::db::Uuid::from_u128(1))).unwrap()
}

#[test]
fn a_record_starts_at_its_state_s_default() {
    assert_eq!(ticket().status, TicketStatus::Open);
}

#[tokio::test]
async fn an_action_moves_the_record_and_raises_its_event() {
    let closed = close(ticket()).await.unwrap();

    assert_eq!(closed.status, TicketStatus::Closed);
    assert_eq!(closed.meta().events().len(), 1);

    let reopened = reopen(closed).await.unwrap();

    assert_eq!(reopened.status, TicketStatus::Open);
    assert_eq!(reopened.meta().events().len(), 1);
}

#[tokio::test]
async fn an_action_moves_only_from_the_states_naming_it() {
    let mut merged = ticket();
    merged.status = TicketStatus::Merged;

    let refused: Result<Ticket> = close(merged).await;

    // `Merged` lists the move to `Closed`, but not as `close`.
    let Err(Error::Invalid(fields)) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(fields[0].field, "status");
}
