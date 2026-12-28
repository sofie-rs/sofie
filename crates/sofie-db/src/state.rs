use sofie_core::variants::Variants;
use sofie_core::{Result, moves};

use crate::Aggregate;

/// The enum in an aggregate's `#[state]` field, which one aggregate holds.
pub trait State: Variants {
    type Record: Aggregate;
    const FIELD: &'static str;
}

#[doc(hidden)]
pub fn advance<S: State>(
    mut record: S::Record,
    state: fn(&mut S::Record) -> &mut S,
    from: &[&str],
    to: S,
    raise: impl FnOnce(&mut S::Record) -> Result<()>,
) -> Result<S::Record> {
    let held = state(&mut record);
    if !from.contains(&held.name()) {
        return Err(moves::refused(S::FIELD, held.name(), to.name()));
    }
    *held = held.to(to, S::FIELD)?;
    raise(&mut record)?;
    Ok(record)
}
