//! Observer-local lower bounds for exact nearest-frontier search.
use super::{
    navigation::Navigation,
    profile::{Member, UnitMoveProfile},
};
use c6_core::{BitSet, HexGeometry, PlotId};

pub(super) fn borders_fog(g: &HexGeometry, seen: &BitSet, p: PlotId) -> bool {
    g.neighbors_raw(p)
        .into_iter()
        .any(|n| n.is_some() && !seen.contains(n.index()))
}

#[derive(Default)]
pub(super) struct Frontiers {
    fields: Vec<(Member, Option<Member>, Vec<u32>)>,
    queue: Vec<PlotId>,
    used: usize,
}

impl Frontiers {
    pub fn clear(&mut self) {
        self.used = 0;
    }

    /// A batch borrows one immutable snapshot and has one observer. Movement
    /// allowances only affect the subsequent forward search.
    pub fn distances(
        &mut self,
        g: &HexGeometry,
        nav: &Navigation,
        seen: &BitSet,
        profile: &UnitMoveProfile,
    ) -> &[u32] {
        if let Some(i) = self.fields[..self.used]
            .iter()
            .position(|(lead, escort, _)| (*lead, *escort) == (profile.lead, profile.escort))
        {
            return &self.fields[i].2;
        }
        let i = self.used;
        self.used += 1;
        if self.fields.len() == i {
            self.fields.push((profile.lead, profile.escort, Vec::new()));
        }
        let field = &mut self.fields[i];
        field.0 = profile.lead;
        field.1 = profile.escort;
        let hops = &mut field.2;
        hops.clear();
        hops.resize(g.plot_count(), u32::MAX);
        let queue = &mut self.queue;
        queue.clear();
        // Test each destination on its own surface. Relaxing incoming
        // cliffs, MP, ZoC and transit costs can only shorten the bound.
        let pass = |p| nav.step(profile, p, p, 0, nav.embarked(p)).is_some();
        for i in seen.iter_ones() {
            let p = PlotId::new(i as u32);
            if borders_fog(g, seen, p) && !nav.conflict(profile, p) && pass(p) {
                hops[i] = 0;
                queue.push(p);
            }
        }
        let mut head = 0;
        while head < queue.len() {
            let p = queue[head];
            head += 1;
            let distance = hops[p.index()] + 1;
            for n in g.neighbors_raw(p) {
                if n.is_some() && hops[n.index()] == u32::MAX && pass(n) {
                    hops[n.index()] = distance;
                    queue.push(n);
                }
            }
        }
        hops
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MapProfile, MatchConfig, SimRuntime, Simulator,
        movement::{
            NavView, SpatialQueries,
            search::{self, PathScratch, Target},
        },
    };
    use c6_core::{PlayerId, RouteTier};
    use c6_rules::{Terrain, stock_rules};
    use c6_state::DeltaLog;

    #[test]
    fn reverse_bounds_and_dial_match_unbounded_dijkstra_including_waypoints() {
        let (rules, ids) = stock_rules();
        let actor = PlayerId::new(0);
        let mut counts = [0; 4];
        for seed in 1..=12 {
            let sim = Simulator::new_stock(MatchConfig {
                map_seed: seed,
                profile: MapProfile::Custom {
                    width: 24,
                    height: 16,
                    wrap_x: seed % 2 == 0,
                },
                ..Default::default()
            });
            for n in [0, 1, 3, 6, 10, 40] {
                let mut state = sim.snapshot();
                let units = state.players().get(actor).unwrap().units.clone();
                let mut log = DeltaLog::new();
                let mut w = state.world_mut(&mut log);
                let center = w.state().units().get(units[0]).unwrap().plot;
                if n == 0 {
                    w.update_player_sight(actor, |p, _, _| {
                        p.visible.clear();
                        p.discovered.clear();
                    });
                }
                let plots: Vec<_> = w
                    .state()
                    .board()
                    .geometry()
                    .in_radius(center, n)
                    .map(|(p, _)| p)
                    .collect();
                for p in plots {
                    if seed % 3 == 0 {
                        w.set_route(p, RouteTier::Railroad);
                    }
                    if seed % 4 == 0 {
                        w.set_terrain(
                            p,
                            if p.index() % 7 == 0 {
                                Terrain::Ocean
                            } else {
                                Terrain::Coast
                            },
                            false,
                        );
                    }
                    let m = crate::visibility::snapshot_plot_for_player(rules, w.state(), actor, p);
                    w.remember_plot(actor, p, m);
                }
                for &unit in &units {
                    w.edit_unit(unit, |u| {
                        u.kind = if seed % 4 == 0 { ids.galley } else { ids.scout };
                    });
                }
                let rt = SimRuntime::rebuild(&state);
                let mut q = SpatialQueries::new(rules, &state, &rt, actor);
                let mut paths = PathScratch::default();
                for &unit in &units {
                    let u = state.units().get(unit).unwrap();
                    let success = search::run::<false>(
                        rules,
                        &state,
                        &mut Navigation::default(),
                        &mut paths,
                        u,
                        NavView::Observed(actor),
                        Target::ExhaustiveFrontier,
                        usize::MAX,
                    );
                    let expected = success.then_some(paths.results.as_slice());
                    let actual = q.frontier(unit);
                    assert_eq!(actual, expected, "seed {seed}, radius {n}, unit {unit:?}");
                    counts[match actual {
                        None => 0,
                        Some([]) => 1,
                        Some(path) if path.last().unwrap().turn == 0 => 2,
                        _ => 3,
                    }] += 1;
                }
            }
        }
        assert!(counts.into_iter().all(|n| n > 0), "{counts:?}");
    }
}
