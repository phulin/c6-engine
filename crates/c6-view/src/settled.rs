use crate::PlayerView;
use c6_core::BitSet;
use c6_state::PlayerKind;

impl PlayerView<'_> {
    /// The XP2 minor strategy's single aggregate verdict. Only areas
    /// containing our own cities and over half explored can contribute.
    /// Neither the underlying shape nor any hidden plot is exposed.
    pub fn settled_island_status(&self) -> Option<bool> {
        if !matches!(
            self.player.kind,
            PlayerKind::CityState | PlayerKind::FreeCities
        ) || self.player.cities.is_empty()
        {
            return None;
        }
        let b = self.state.board();
        let mut seen = BitSet::new(b.plot_count());
        let mut pending = Vec::new();
        // An area twice as large as all explored plots cannot qualify.
        // This avoids a continent-wide flood every early activation.
        let limit = 2 * self.player.discovered.count_ones() as usize;
        if limit == 0 {
            return None;
        }
        let mut status = None;
        for (_, c) in self.owned_cities() {
            if !seen.insert(c.plot.index()) {
                continue;
            }
            pending.clear();
            pending.push(c.plot);
            let mut cursor = 0;
            let mut revealed = 0usize;
            while cursor < pending.len() && pending.len() < limit {
                let p = pending[cursor];
                cursor += 1;
                revealed += usize::from(self.is_discovered(p));
                for n in b.geometry().neighbors_raw(p) {
                    if n.is_some() && b.is_passable_land(n) && seen.insert(n.index()) {
                        pending.push(n)
                    }
                }
            }
            let size = pending.len();
            if size >= limit {
                // An unfinished search must not split the next city's area.
                for &p in &pending {
                    seen.remove(p.index());
                }
            } else if 2 * revealed > size {
                let coast = pending.iter().filter(|&&p| b.is_coastal_land(p)).count();
                if coast < size * 20 / 100 {
                    return Some(false);
                }
                status = Some(true)
            }
        }
        status
    }
}

impl PlayerView<'_> {
    /// Whether a discovered location belongs to a settlement region.
    /// Water and unassigned islands have none.
    pub fn has_observed_region(&self, plot: c6_core::PlotId) -> bool {
        plot.index() < self.plot_count()
            && self.is_discovered(plot)
            && self
                .state
                .board()
                .camp_regions()
                .get(plot.index())
                .is_some_and(|&id| id != 0)
    }
}
