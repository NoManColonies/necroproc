//! Reserve proposed starts before handing work to detached tasks.
use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;

use crate::entity::ProcessName;

/// Overlapping walks may acquire the same dependency. The last walk
/// releases its reservation; after that the state watch speaks alone.
pub(crate) type Pending = Arc<Mutex<BTreeMap<ProcessName, usize>>>;

pub(crate) struct Reservation {
    pending: Pending,
    names: Vec<ProcessName>,
}

impl Reservation {
    pub(crate) fn claim(
        pending: &Pending,
        counts: &mut BTreeMap<ProcessName, usize>,
        names: Vec<ProcessName>,
    ) -> Arc<Self> {
        for name in &names {
            *counts.entry(name.clone()).or_default() += 1;
        }
        Arc::new(Self {
            pending: pending.clone(),
            names,
        })
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut pending = self.pending.lock();
        for name in &self.names {
            let count = pending.get_mut(name).expect("reserved until release");
            *count -= 1;
            if *count == 0 {
                pending.remove(name);
            }
        }
    }
}
