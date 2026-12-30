//! Observer-local lower bounds for exact nearest-frontier search.
use super::{
    navigation::{Nav, Regions},
    profile::{Member, UnitMoveProfile},
};
use c6_core::{BitSet, HexGeometry, PlotId};

pub(super) fn borders_fog(g: &HexGeometry, seen: &BitSet, p: PlotId) -> bool {
    g.neighbors_raw(p)
        .into_iter()
        .any(|n| n.is_some() && !seen.contains(n.index()))
}

/// The old map is only a comparison key. Both newly discovered and
/// newly hidden cells matter when scratch crosses observers or snapshots.
#[derive(Default)]
struct Boundary {
    shape: (u16, u16, bool),
    previous: BitSet,
    plots: BitSet,
    count: usize,
}

impl Boundary {
    fn sync(&mut self, g: &HexGeometry, seen: &BitSet) {
        let shape = (g.width(), g.height(), g.wrap_x());
        let fresh = self.shape != shape;
        if fresh {
            self.shape = shape;
            self.previous = BitSet::new(seen.len());
            self.plots = BitSet::new(seen.len());
            self.count = 0;
        }
        let plots = &mut self.plots;
        let count = &mut self.count;
        let mut update = |p: PlotId| {
            let i = p.index();
            if seen.contains(i) && borders_fog(g, seen, p) {
                *count += usize::from(plots.insert(i));
            } else {
                *count -= usize::from(plots.remove(i));
            }
        };
        if fresh {
            self.previous
                .union_diff(seen, |i| update(PlotId::new(i as u32)));
        } else {
            self.previous.replace_diff(seen, |i| {
                let p = PlotId::new(i as u32);
                update(p);
                for n in g.neighbors_raw(p) {
                    if n.is_some() {
                        update(n);
                    }
                }
            });
        }
    }
}

// Failed entries are independent of the predecessor in the reverse graph.
// Do not retry impassable cells from all six directions.
const BLOCKED: u32 = u32::MAX - 1;
const SEED: u8 = 6;

struct Field {
    lead: Member,
    escort: super::profile::Escorts,
    component: Option<u32>,
    distance: Vec<u32>,
    next: Vec<u8>,
    queue: Vec<Vec<PlotId>>,
    head: u32,
    pending: usize,
    cap: u32,
}

#[derive(Default)]
pub(super) struct Frontiers {
    boundary: Boundary,
    synced: bool,
    checked: bool,
    inputs: super::navigation::ReverseInputs,
    fields: Vec<Field>,
    used: usize,
}

/// Settled distances in quarter MP. An undiscovered tile is at least
/// as distant as the current queue minimum, even if we stop early.
#[derive(Clone, Copy)]
pub(super) struct Bound<'a> {
    distance: &'a [u32],
    next: &'a [u8],
    boundary: &'a BitSet,
    floor: u32,
}
impl Bound<'_> {
    pub fn successor(self, p: PlotId) -> Option<usize> {
        let dir = self.next[p.index()];
        (dir != SEED).then_some(dir as usize)
    }

    pub fn goal(self, p: PlotId) -> bool {
        self.boundary.contains(p.index())
    }

    pub fn quarters(self, p: PlotId) -> u32 {
        self.distance[p.index()].min(self.floor)
    }
}

impl Frontiers {
    pub fn clear(&mut self) {
        self.checked = false;
        self.synced = false;
    }

    pub fn boundary(&mut self, g: &HexGeometry, seen: &BitSet) -> Option<&BitSet> {
        if !self.synced {
            if self.boundary.shape != (g.width(), g.height(), g.wrap_x())
                || self.boundary.previous != *seen
            {
                self.used = 0;
                self.boundary.sync(g, seen);
            }
            self.synced = true;
        }
        (self.boundary.count != 0).then_some(&self.boundary.plots)
    }

    /// Resume the shared reverse search up to the requesting scout. Each
    /// accepted plot enters the queue at most once per profile and batch.
    pub fn distances(
        &mut self,
        g: &HexGeometry,
        nav: &Nav<'_>,
        regions: &Regions,
        profile: &UnitMoveProfile,
        start: PlotId,
        cap: u32,
    ) -> Option<Bound<'_>> {
        if !self.checked {
            if !self.inputs.sync(nav) {
                self.used = 0;
            }
            self.checked = true;
        }
        let components = regions.labeled(nav, profile);
        let component = components.get(start.index()).copied().filter(|&id| id != 0);
        let matches = |field: &Field| {
            (field.component.is_none() || field.component == component)
                && field.cap == cap
                && field.lead == profile.lead
                && field.escort == profile.escort
        };

        let i = if let Some(i) = self.fields[..self.used].iter().position(matches) {
            i
        } else {
            let i = self.used;
            self.used += 1;
            if i == self.fields.len() {
                self.fields.push(Field {
                    lead: profile.lead,
                    escort: profile.escort,
                    component,
                    distance: Vec::new(),
                    next: Vec::new(),
                    queue: Vec::new(),
                    head: 0,
                    pending: 0,
                    cap,
                });
            }
            let field = &mut self.fields[i];
            field.lead = profile.lead;
            field.escort = profile.escort;
            field.component = component;
            field.next.resize(g.plot_count(), SEED);
            field.distance.clear();
            field.distance.resize(g.plot_count(), u32::MAX);
            field.queue.resize_with(cap as usize + 1, Vec::new);
            for q in &mut field.queue {
                q.clear();
            }
            field.cap = cap;
            field.head = 0;
            field.pending = 0;
            for j in self.boundary.plots.iter_ones() {
                let p = PlotId::new(j as u32);
                if component.is_none_or(|id| components[j] == id) && !nav.conflict(profile, p) {
                    field.discover(nav, profile, p, SEED);
                }
            }
            i
        };
        let field = &mut self.fields[i];
        while field.distance[start.index()] == u32::MAX {
            if field.pending == 0 {
                return None;
            }
            let bucket = (field.head % (field.cap + 1)) as usize;
            let Some(p) = field.queue[bucket].pop() else {
                field.head += 1;
                continue;
            };
            field.pending -= 1;
            for (dir, n) in g.neighbors_raw(p).into_iter().enumerate() {
                if n.is_some() && field.distance[n.index()] == u32::MAX {
                    field.discover(nav, profile, n, ((dir + 3) % 6) as u8);
                }
            }
        }
        if field.distance[start.index()] == BLOCKED {
            return None;
        }
        Some(Bound {
            distance: &field.distance,
            next: &field.next,
            boundary: &self.boundary.plots,
            // A warm field can already extend past this start. Clamp at
            // its own distance so A* ties never depend on query history.
            floor: field.distance[start.index()],
        })
    }
}

impl Field {
    /// Schedule p at distance(p) + entry(p). When popped, that is the
    /// distance offered to *every* predecessor. Offers are nondecreasing,
    /// so the first one fixes the distance without a decrease-key.
    #[inline]
    fn discover(&mut self, nav: &Nav<'_>, profile: &UnitMoveProfile, p: PlotId, next: u8) {
        let Some(cost) = nav.minimum_entry(profile, p) else {
            self.distance[p.index()] = BLOCKED;
            return;
        };
        self.next[p.index()] = next;
        self.distance[p.index()] = self.head;
        let due = self.head + cost.quarters().min(self.cap);
        self.queue[(due % (self.cap + 1)) as usize].push(p);
        self.pending += 1;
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
    use c6_core::{Direction, MovementPoints as Mp, PlayerId, RouteTier};
    use c6_rules::{Terrain, stock_rules};

    #[test]
    fn boundary_tracks_discovery_rollback_and_different_wrapped_maps() {
        let mut index = Frontiers::default();
        for (width, height, wrap) in [
            (12, 8, false),
            (12, 8, true),
            (8, 12, true),
            (16, 10, false),
        ] {
            let g = HexGeometry::new(width, height, wrap);
            let mut seen = BitSet::new(g.plot_count());
            for step in 0..=2 * g.plot_count() + 1 {
                if step < g.plot_count() {
                    seen.insert(step);
                } else if step == 2 * g.plot_count() + 1 {
                    for i in (0..g.plot_count()).step_by(3) {
                        seen.insert(i);
                    }
                } else if step > g.plot_count() {
                    seen.remove(step - 1 - g.plot_count());
                }
                index.clear();
                let actual = index.boundary(&g, &seen);
                let mut expected = BitSet::new(seen.len());
                for i in seen.iter_ones() {
                    if borders_fog(&g, &seen, PlotId::new(i as u32)) {
                        expected.insert(i);
                    }
                }
                assert_eq!(actual, (expected.count_ones() != 0).then_some(&expected));
            }
        }
    }

    #[test]
    fn reverse_bounds_and_dial_match_dijkstra_arrival_cost_and_repeat_exactly() {
        let rules = stock_rules();
        let actor = PlayerId::new(0);
        let mut counts = [0; 4];
        for seed in 1..=24 {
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
                let mut context = crate::SimRuntime::setup();
                let mut w = state.world_mut(&mut context);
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
                if seed > 12 && seed % 2 == 1 {
                    w.player_facts_mut(actor)
                        .unwrap()
                        .techs
                        .insert(c6_core::TechKind::Shipbuilding.index());
                }
                for p in plots {
                    if seed > 12 {
                        if p.index() % 3 == 0 {
                            w.set_river(p, Direction::East);
                        }
                        if p.index() % 5 == 0 {
                            w.set_cliff(p, Direction::NorthEast);
                        }
                        if p.index() % 7 < 3 {
                            w.set_route(p, RouteTier::Modern);
                        }
                    } else if seed % 3 == 0 {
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
                        u.kind = if seed % 4 == 0 {
                            c6_core::UnitKind::Galley
                        } else {
                            c6_core::UnitKind::Scout
                        };
                        if seed > 12 {
                            // A fractional fresh pool can still enter an
                            // expensive first hex. Test below one quarter too.
                            u.movement = Mp::from_q8(13 + 71 * (seed as u32 % 7));
                            u.movement_start = u.movement;
                        }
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
                        &rt,
                        &mut crate::movement::navigation::Navigation::default(),
                        &mut paths,
                        u,
                        NavView::Observed(actor),
                        Target::ExhaustiveFrontier,
                        usize::MAX,
                        None,
                    );
                    let expected = success.then_some(paths.results.as_slice());
                    if seed > 12 {
                        // Prepare component labels before searching.
                        let _ = q.route(unit, PlotId::new(0));
                    }
                    let actual = q.frontier(unit);
                    let cost =
                        |path: &[search::Arrival]| path.last().map(|a| (a.turn, a.remaining));
                    assert_eq!(
                        actual.map(cost),
                        expected.map(cost),
                        "seed {seed}, radius {n}, unit {unit:?}"
                    );
                    let cached = actual.map(<[_]>::to_vec);
                    if let Some(end) = actual.and_then(|p| p.last()) {
                        assert!(
                            end.can_stop
                                && borders_fog(
                                    state.board().geometry(),
                                    &state.players().get(actor).unwrap().discovered,
                                    end.plot
                                )
                        );
                    }
                    counts[match actual {
                        None => 0,
                        Some([]) => 1,
                        Some(path) if path.last().unwrap().turn == 0 => 2,
                        _ => 3,
                    }] += 1;
                    let scratch = q.into_scratch(None);
                    q = SpatialQueries::with_scratch(rules, &state, &rt, actor, scratch);
                    assert_eq!(
                        q.frontier(unit),
                        cached.as_deref(),
                        "unstable path at seed {seed}, radius {n}"
                    );
                }
            }
        }
        assert!(counts.into_iter().all(|n| n > 0), "{counts:?}");
    }
}
