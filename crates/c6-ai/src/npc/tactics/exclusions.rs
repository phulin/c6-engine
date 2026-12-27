//! Empty search disks are geometric facts. Never cache an eligibility,
//! pathfinding or tactical failure: a single step can remove a blocker,
//! bring support into range, exhaust an escort or change an assignment.
use super::*;
use c6_core::BitSet;

#[derive(Default, Debug)]
pub(super) struct Exclusions {
    pub(super) sites: EmptyDisks,
    pub(super) captures: EmptyDisks,
    candidates: BitSet,
}

impl Exclusions {
    pub(super) fn capture_targets(
        &mut self,
        v: &PlayerView<'_>,
        plots: impl Iterator<Item = PlotId>,
    ) {
        if self.candidates.len() != v.plot_count() {
            self.candidates = BitSet::new(v.plot_count());
        } else {
            self.candidates.clear();
        }
        for p in plots {
            self.candidates.insert(p.index());
        }
        self.captures.observe(v, &self.candidates);
    }
}

#[derive(Default, Debug)]
pub(super) struct EmptyDisks {
    targets: BitSet,
    origins: Vec<PlotId>,
    // Lower bound on distance to any candidate. Zero means untested.
    clearance: Vec<u32>,
}

impl EmptyDisks {
    pub(super) fn observe(&mut self, v: &PlayerView<'_>, current: &BitSet) {
        if self.targets == *current {
            return;
        }
        if self.targets.len() != current.len() {
            self.origins.clear();
            self.clearance.clear();
            self.clearance.resize(current.len(), 0);
        } else if !self.origins.is_empty() {
            // Removals cannot invalidate a negative. Shrink only those
            // disks intersecting an addition, respecting wrapped seams.
            for i in current.difference(&self.targets) {
                let target = PlotId::new(i as u32);
                self.origins.retain(|&origin| {
                    let d = &mut self.clearance[origin.index()];
                    *d = (*d).min(v.distance(origin, target));
                    *d > 0
                });
            }
        }
        self.targets.clone_from(current);
    }
    pub(super) fn contains(&self, plot: PlotId) -> bool {
        self.targets.contains(plot.index())
    }
    pub(super) fn excludes(&self, origin: PlotId, radius: u32) -> bool {
        radius < self.clearance[origin.index()]
    }
    pub(super) fn record(&mut self, origin: PlotId, radius: u32) {
        let d = &mut self.clearance[origin.index()];
        if *d == 0 {
            self.origins.push(origin)
        }
        *d = (*d).max(radius.saturating_add(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_targets_shrink_only_the_intersected_disk_and_never_cover_a_wider_search() {
        let sim = c6_sim::Simulator::new_stock(Default::default());
        let v = PlayerView::from_simulator(&sim, PlayerId::new(0)).unwrap();
        let mut cache = Exclusions::default();
        let p = PlotId::new(0);
        let far = PlotId::new((v.map_width() / 2).into());
        cache.capture_targets(&v, [].into_iter());
        cache.captures.record(p, 4);
        cache.captures.record(far, 4);
        assert!(!cache.captures.excludes(p, 5));
        let next = if v.wraps_x() {
            PlotId::new(u32::from(v.map_width() - 1))
        } else {
            PlotId::new(1)
        };
        cache.capture_targets(&v, [next].into_iter());
        assert!(!cache.captures.excludes(p, 1));
        assert!(cache.captures.excludes(p, 0));
        assert!(cache.captures.excludes(far, 4));
        cache.capture_targets(&v, [far].into_iter());
        assert!(!cache.captures.excludes(far, 0));
    }
}
