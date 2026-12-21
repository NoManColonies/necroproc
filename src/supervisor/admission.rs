//! Reserve proposed starts before handing work to detached tasks.
use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;

use crate::entity::ProcessName;

// Keep each destination's rules visible before its selection is published.
// Overlapping walks can reserve different bodies for the same name.
type Claim = (ProcessName, Vec<ProcessName>);
pub(crate) type Pending = Arc<Mutex<BTreeMap<Claim, usize>>>;

pub(crate) struct Reservation {
    pending: Pending,
    claims: Vec<Claim>,
}

impl Reservation {
    pub(crate) fn claim(
        pending: &Pending,
        counts: &mut BTreeMap<Claim, usize>,
        claims: Vec<Claim>,
    ) -> Arc<Self> {
        for claim in &claims {
            *counts.entry(claim.clone()).or_default() += 1;
        }
        Arc::new(Self {
            pending: pending.clone(),
            claims,
        })
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut pending = self.pending.lock();
        for claim in &self.claims {
            let count = pending.get_mut(claim).expect("reserved until release");
            *count -= 1;
            if *count == 0 {
                pending.remove(claim);
            }
        }
    }
}
