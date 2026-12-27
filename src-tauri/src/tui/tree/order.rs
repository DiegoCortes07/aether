use super::{projects, RadarRow};
use std::collections::HashMap;

/// The board remembers the relative order of visible projects and sessions, not their ages.
/// Header IDs have a reserved prefix, so the two sets of keys cannot collide.
#[derive(Default)]
pub(in crate::tui) struct Order(HashMap<String, usize>);

impl Order {
    /// Observe the unfiltered list so folding a project or typing into the filter cannot shuffle it.
    /// New entries start in radar order ahead of the existing ones; vanished IDs are forgotten.
    pub(in crate::tui) fn observe(&mut self, rows: &[RadarRow], groups: &[(String, String)]) {
        let mut ids = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (row, (project, _)) in rows.iter().zip(projects(rows, groups)) {
            if row.depth == 0 && seen.insert(project.clone()) { ids.push(project); }
            ids.push(row.id.clone());
        }
        ids.sort_by_key(|id| self.rank(id));
        self.0 = ids.into_iter().enumerate().map(|(rank, id)| (id, rank)).collect();
    }

    pub(super) fn rank(&self, id: &str) -> Option<usize> {
        self.0.get(id).copied()
    }

    /// Sort siblings without detaching their descendants. Each key starts with all its parents'
    /// ranks, so the parent sorts immediately before its own subtree, even for a new child.
    pub(super) fn order_children(&self, family: &mut [&RadarRow]) {
        if family.len() < 3 || self.0.is_empty() { return; }
        let mut branch = Vec::new();
        let mut keyed = Vec::with_capacity(family.len());
        for &row in family.iter() {
            branch.truncate(row.depth);
            branch.push(self.rank(&row.id));
            keyed.push((branch.clone(), row));
        }
        keyed.sort_by(|a, b| a.0.cmp(&b.0));
        for (target, (_, row)) in family.iter_mut().zip(keyed) {
            *target = row;
        }
    }
}
