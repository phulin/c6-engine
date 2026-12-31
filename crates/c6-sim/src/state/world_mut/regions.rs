//! Land-region assignment and city exploration history.
use super::WorldMut;
use c6_core::{Direction, EntityId, PlayerId, PlotId};

impl WorldMut<'_> {
    pub fn set_territories(&mut self, ids: Vec<u16>, classes: Vec<c6_rules::TerritoryClass>) {
        self.assign_territories(
            ids,
            classes
                .into_iter()
                .map(|class| (class, true, None))
                .collect(),
        );
    }

    pub(crate) fn assign_territories(
        &mut self,
        ids: Vec<u16>,
        classes: Vec<(c6_rules::TerritoryClass, bool, Option<usize>)>,
    ) {
        use crate::state::board::Territory;
        let b = self.board();
        let mut rows: Vec<_> = classes
            .iter()
            .map(|&(class, nameable, _)| Territory {
                class,
                nameable,
                plots: 0,
                coastal: 0,
                coastal_hills: 0,
                rivers: 0,
                wonders: 0,
                features: vec![],
                coordinate_sum: [0; 2],
                bounds: [0; 4],
                name: None,
            })
            .collect();
        let mut wonders = Vec::new();
        for (i, &id) in ids.iter().enumerate() {
            if id == 0 {
                continue;
            }
            let j = usize::from(id - 1);
            let t = &mut rows[j];
            let p = PlotId::from_index(i);
            let c = b.geometry().coord(p);
            let (x, y) = (c.x, c.y);
            if let Some(seed) = classes[j].2 {
                // The pathfinder reserves the seed before JoinTerritory.
                if seed == i {
                    t.bounds = [x, x, y, y];
                    continue;
                }
                let [w, e, s, n] = &mut t.bounds;
                if x < *w {
                    *w = x
                } else if x > *e {
                    *e = x
                } else if y < *s {
                    *s = y
                } else if y > *n {
                    *n = y
                }
            } else {
                t.bounds[1] = t.bounds[1].max(x);
                t.bounds[3] = t.bounds[3].max(y);
            }
            t.plots += 1;
            t.coordinate_sum[0] += u32::from(x);
            t.coordinate_sum[1] += u32::from(y);
            if b.is_coastal_land(p) {
                t.coastal += 1;
                t.coastal_hills +=
                    u32::from(b.is_hills(p) || b.terrain(p) == c6_rules::Terrain::Mountain);
            }
            if [Direction::SouthWest, Direction::East, Direction::SouthEast]
                .iter()
                .any(|&d| b.has_river_edge(p, d))
            {
                t.rivers += 1;
            }
            if let Some(kind) = b.natural_wonder(p) {
                if !wonders.contains(&kind) {
                    wonders.push(kind);
                    t.wonders += 1;
                }
            } else {
                let f = b.feature(p);
                if f != c6_rules::Feature::None {
                    if let Some(row) = t.features.iter_mut().find(|row| row.0 == f) {
                        row.1 += 1;
                    } else {
                        t.features.push((f, 1));
                    }
                }
            }
        }
        self.state.board.territory_ids = ids;
        self.state.board.territories = rows;
    }

    pub fn name_territory(&mut self, plot: PlotId, player: PlayerId, name: u16) {
        let board = &mut self.state.board;
        let i = usize::from(board.territory_ids[plot.index()]) - 1;
        let t = &mut board.territories[i];
        assert!(t.name.is_none() && name < c6_rules::NamePool::Territory(t.class).count());
        t.name = Some((name, player));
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
    }

    /// Collect known regions once at activation. A later discovery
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
        let known = &mut self.state.exploration[owner.index()].known;
        known.grow(board.camp_eligible.len() + 1);
        known.clear();
        for i in player.discovered.iter_ones() {
            let id = labels[i];
            if id != 0 {
                known.insert(usize::from(id));
            }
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
        history.primary.grow(board.camp_eligible.len() + 1);
        history.secondary.grow(board.camp_eligible.len() + 1);
        let origin = board.camp_regions[center.index()];
        let mut add = |region| {
            if !history.primary.insert(usize::from(region)) {
                return;
            }
            history.secondary.remove(usize::from(region));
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
                history.secondary.insert(usize::from(next));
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
