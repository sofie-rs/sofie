use sofie::db::Uuid;
use sofie::prelude::*;

use crate::audit::{AuditAction, AuditEntry, CreateAuditEntry};
use order_contract::{OrderCancelled, OrderPlaced};

#[on]
pub async fn audit_placement(event: OrderPlaced, clock: Clock) -> Result<AuditEntry> {
    record(event.order, AuditAction::Placed, &clock)
}

#[on]
pub async fn audit_cancellation(event: OrderCancelled, clock: Clock) -> Result<AuditEntry> {
    record(event.order, AuditAction::Cancelled, &clock)
}

fn record(order: Uuid, action: AuditAction, clock: &Clock) -> Result<AuditEntry> {
    let entry = CreateAuditEntry {
        order: Id::from_uuid(order),
        action,
        recorded_at: clock.now(),
    };
    AuditEntry::create(entry, ())
}
