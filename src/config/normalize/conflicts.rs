use super::*;
use crate::error::config::ConflictSnafu;

/// Each possible root selects one dependency preset per name. Keep
/// predecessors rather than copying entire paths through a diamond.
pub(super) fn validate(nodes: &BTreeMap<ProcessName, ResolvedProcess>) -> Result<(), ConfigError> {
    if nodes
        .values()
        .flat_map(|n| n.presets.values())
        .all(|i| i.conflict_with.is_empty())
    {
        return Ok(());
    }
    for (root, node) in nodes {
        for body in node.presets.values() {
            let mut plan = BTreeMap::new();
            let mut stack = vec![(root, body, None)];
            while let Some((name, selection, parent)) = stack.pop() {
                let std::collections::btree_map::Entry::Vacant(slot) = plan.entry(name) else {
                    continue;
                };
                slot.insert((selection, parent));
                for dep in &selection.depends_on {
                    let child = &nodes[dep];
                    stack.push((dep, &child.presets[&child.default_dep_preset], Some(name)));
                }
            }
            let path = |name: &ProcessName| {
                let mut parts = Vec::new();
                let mut current = Some(name);
                while let Some(n) = current {
                    let (selection, parent) = plan[n];
                    parts.push(format!("{n} ({})", selection.preset));
                    current = parent;
                }
                parts.reverse();
                parts.join(" -> ")
            };
            for (name, (selection, _)) in &plan {
                for peer in &selection.conflict_with {
                    if plan.contains_key(peer) {
                        return ConflictSnafu {
                            message: format!(
                                "{} lists `{peer}`, required by the same plan: {}",
                                path(name),
                                path(peer)
                            ),
                        }
                        .fail();
                    }
                }
            }
        }
    }
    Ok(())
}
