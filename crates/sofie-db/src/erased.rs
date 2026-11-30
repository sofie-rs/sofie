use sofie_core::{Error, Result};

use crate::aggregate::table;
use crate::{Aggregate, Outcome, Plan, Write};

#[must_use]
pub struct Erased<A> {
    record: A,
}

impl<A: Aggregate> Erased<A> {
    pub(crate) fn new(record: A) -> Self {
        Self { record }
    }
}

impl<A: Aggregate> Outcome for Erased<A> {
    fn plan(&self, plan: &mut Plan<'_>) -> Result<()> {
        let record = &self.record;
        let meta = record.meta();
        let Some(loaded) = meta.snapshot.as_ref() else {
            return Err(Error::internal_message(format!(
                "a `{}` that was never saved cannot be deleted permanently",
                A::NAME
            )));
        };
        #[cfg_attr(not(feature = "children"), expect(unused_variables))]
        let owned_through_parent = crate::unit_of_work::refuse_beyond_reach(record, plan.reach())?;
        #[cfg(feature = "children")]
        if let Some(owner) = owned_through_parent {
            let check =
                crate::children::through::ownership_check::<A>(meta.id(), owner, plan.dialect());
            plan.push_as::<A>(check);
        }
        plan.raise(meta.events());
        crate::prune::plan_deletion(std::slice::from_ref(record), plan)?;
        let write = Write {
            id: meta.id(),
            owner: record.owner(),
            stamp: plan.stamp(),
            table: table::<A>(),
            loaded: Some(loaded),
            fields: &loaded.fields,
            stored: &loaded.stored,
        };
        for (behavior, _) in &write.table.behaviors {
            behavior.erased(&write, plan)?;
        }
        Ok(())
    }
}
