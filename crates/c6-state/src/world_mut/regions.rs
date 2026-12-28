//! Land-region assignment and city exploration history.
use super::{Delta, WorldMut};
use c6_core::{PlayerId, PlotId};

impl WorldMut<'_> {
    pub fn set_territories(&mut self, ids: Vec<u16>, classes: Vec<c6_rules::TerritoryClass>) {
        assert_eq!(ids.len(), self.state.board.plot_count());
        assert!(ids.iter().all(|&i| usize::from(i) <= classes.len()));
        self.state.board.territory_ids = ids;
        self.state.board.territories = classes
            .into_iter()
            .map(|class| crate::board::Territory { class, name: None })
            .collect();
        self.deltas.push(Delta::RegionsChanged);
    }

    pub fn name_territory(&mut self, plot: PlotId, player: PlayerId, name: u16) {
        let board = &mut self.state.board;
        let i = usize::from(board.territory_ids[plot.index()]) - 1;
        let t = &mut board.territories[i];
        assert!(t.name.is_none() && name < t.class.name_count());
        t.name = Some((name, player));
        self.deltas.push(Delta::RegionsChanged);
    }

    pub fn set_camp_regions(&mut self, labels: Vec<u16>) {
        let count = labels.iter().copied().max().unwrap_or_default();
        self.set_map_regions(labels, vec![true; usize::from(count)]);
    }

    pub fn set_map_regions(&mut self, labels: Vec<u16>, camp_eligible: Vec<bool>) {
        self.set_linked_regions(labels, camp_eligible, Vec::new());
    }

    pub fn set_linked_regions(
        &mut self,
        labels: Vec<u16>,
        camp_eligible: Vec<bool>,
        links: Vec<[u16; 2]>,
    ) {
        assert!(
            links
                .iter()
                .flatten()
                .all(|&id| id > 0 && usize::from(id) <= camp_eligible.len())
        );
        self.state.board.choke_links = links;
        assert_eq!(labels.len(), self.state.board.plot_count());
        assert!(
            labels
                .iter()
                .all(|&r| usize::from(r) <= camp_eligible.len())
        );
        self.state.board.camp_regions = labels;
        self.state.board.camp_eligible = camp_eligible;
        self.deltas.push(Delta::RegionsChanged);
    }

    /// Targets collects known regions once at activation. A later discovery
    /// cannot redirect another unit's tertiary search in that activation.
    pub fn collect_exploration_regions(&mut self, owner: PlayerId) {
        let board = &self.state.board;
        let labels = board.camp_regions();
        if labels.is_empty() {
            return;
        }
        let Some(player) = self.state.players.get(owner) else {
            return;
        };
        let mut seen = c6_core::BitSet::new(board.camp_eligible.len() + 1);
        let mut known = Vec::new();
        for i in player.discovered.iter_ones() {
            let id = labels[i];
            if id != 0 && seen.insert(usize::from(id)) {
                known.push(id);
            }
        }
        let regions = &mut self.state.exploration[owner.index()];
        if known != regions.known {
            regions.known = known;
            self.deltas.push(Delta::PlayerChanged { player: owner });
        }
    }

    // OnFoundCity runs on both placement and ownership transfer. Losing a
    // city never withdraws regions, even when no current city overlaps.
    pub(super) fn register_city_regions(&mut self, owner: PlayerId, center: PlotId) {
        let board = &self.state.board;
        let continent = board.continent(center);
        if let Some(player) = self.state.players.get_mut(owner)
            && !player.settled_continents.contains(&continent)
        {
            player.settled_continents.push(continent);
        }
        if board.camp_regions.is_empty() {
            return;
        }
        let history = &mut self.state.exploration[owner.index()];
        let origin = board.camp_regions[center.index()];
        let mut add = |region| {
            if history.primary.contains(&region) {
                return;
            }
            history.primary.push(region);
            history.secondary.retain(|&r| r != region);
            for &[a, b] in &board.choke_links {
                let next = if region == a {
                    b
                } else if region == b {
                    a
                } else {
                    continue;
                };
                // A later primary may add an older primary back as a
                // secondary. Only duplicates in the latter are suppressed.
                if !history.secondary.contains(&next) {
                    history.secondary.push(next);
                }
            }
        };
        add(origin);
        if origin != 0 {
            for p in board.geometry().city_plots(center) {
                let r = board.camp_regions[p.index()];
                if r != 0 && r != origin {
                    add(r);
                }
            }
        }
    }
}
