//! The table has one index space for painting, scrolling and dispatch.
use crate::entity::State;
use crate::tui::driver::DashboardDriver;
use crate::wire::ProcessSummary;

#[derive(Clone, Copy, Debug)]
pub(in crate::tui) enum Entry<'a> {
    Marker { name: &'a str, folded: bool },
    Process(&'a ProcessSummary),
}

impl Entry<'_> {
    pub(in crate::tui) fn hints(self, legs: &mut Vec<(&'static str, &'static str)>) {
        match self {
            Self::Marker { folded, .. } => {
                legs.push(("enter", if folded { "expand" } else { "collapse" }))
            }
            Self::Process(summary) => {
                legs.push(("enter", "menu"));
                if summary.presets.len() >= 2 {
                    legs.push(("space", "presets"));
                }
                legs.push(("p", if summary.pinned { "unpin" } else { "pin" }));
                if matches!(
                    summary.state,
                    State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
                ) {
                    legs.push(("r", "restart"));
                }
            }
        }
    }
}

/// Labels for the two table rows. Keep the full name on the summary for
/// search, telemetry and actions.
pub(super) fn labels(summary: &ProcessSummary) -> (Option<&str>, &str) {
    let name = summary.name.as_str();
    match name.split_once('/') {
        Some((group, local)) => (Some(group), local),
        None => (None, name),
    }
}

fn workspace(summary: &ProcessSummary) -> Option<&str> {
    labels(summary).0
}

impl DashboardDriver {
    /// Only workspaces with matching members get a marker. Filtering preserves
    /// the server's name order, so all members of a group are contiguous.
    pub(in crate::tui) fn entries<'a>(&self, summaries: &'a [ProcessSummary]) -> Vec<Entry<'a>> {
        let filter = self.filter_set();
        let mut entries = Vec::with_capacity(summaries.len());
        let mut previous = None;
        let mut folded = false;
        for summary in super::filtered_catalog(summaries, filter.as_ref(), &self.table_search) {
            let group = workspace(summary);
            if previous != group {
                previous = group;
                folded = group.is_some_and(|name| self.folded.contains(name));
                if let Some(name) = group {
                    entries.push(Entry::Marker { name, folded });
                }
            }
            if !folded {
                entries.push(Entry::Process(summary));
            }
        }
        entries
    }

    pub(in crate::tui) fn render_entries<'a>(
        &mut self,
        summaries: &'a [ProcessSummary],
    ) -> Vec<Entry<'a>> {
        // A search or category can hide a group temporarily. Only the
        // unfiltered catalog can retire its fold state.
        if !self.folded.is_empty() {
            let live: std::collections::BTreeSet<_> =
                summaries.iter().filter_map(workspace).collect();
            self.folded.retain(|name| live.contains(name.as_str()));
        }
        let entries = self.entries(summaries);
        let clamp = |index: usize| entries.len().checked_sub(1).map(|last| index.min(last));
        self.table_selected = self.table_selected.and_then(clamp);
        self.hover = self.hover.and_then(clamp);
        entries
    }

    pub(in crate::tui) fn toggle_workspace(&mut self, name: &str, summaries: &[ProcessSummary]) {
        if !self.folded.remove(name) {
            self.folded.insert(name.to_owned());
        }
        self.settle_selection(self.entries(summaries).len());
    }
}
