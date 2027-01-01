//! Slow coordinate-based oracle for the inward-ring sight rules. Independent
//! of the sector table, its indexing, and the two-row propagation algorithm.
use super::visit_sight;
use crate::state::{Board, GameState};
use c6_core::{BitSet, EntityId, PlotId};
use c6_rules::{Feature, Terrain};

pub(super) fn reference(board: &Board, origin: PlotId, radius: u32) -> BitSet {
    let g = board.geometry();
    let mut seen = BitSet::new(g.plot_count());
    let mut obstruction = vec![(0, false); g.plot_count()];
    let terrain_level = |p| match board.terrain(p) {
        Terrain::Mountain => 2,
        _ => board.is_hills(p) as u8,
    };
    let eye = terrain_level(origin);
    let offset = |p| {
        let a = g.coord(origin);
        let b = g.coord(p);
        let y = b.y as i32 - a.y as i32;
        let x = 2 * (b.x as i32 - a.x as i32) + (b.y & 1) as i32 - (a.y & 1) as i32;
        (x, y)
    };
    seen.insert(origin.index());
    for ring in 1..=radius {
        for i in 0..g.plot_count() {
            let p = PlotId::from_index(i);
            if g.distance(origin, p) != ring {
                continue;
            }
            let h = terrain_level(p)
                + board
                    .landmark(p)
                    .map_or(board.feature(p).blocks_sight() as u8, |s| s.sight);
            let (x, y) = offset(p);
            let mut parents = Vec::new();
            for n in g.neighbors_raw(p) {
                if n.is_none() || g.distance(origin, n) != ring - 1 {
                    continue;
                }
                let (nx, ny) = offset(n);
                let (height, partial) = obstruction[n.index()];
                parents.push((partial, (x * ny - y * nx).abs(), height));
            }
            parents.sort_unstable();
            let (partial, distance, low) = parents[0];
            let split = !partial
                && parents.get(1).is_some_and(|&(other, dist, high)| {
                    !other && distance == dist && high != low && high > h
                });
            obstruction[i] = (h.max(low), split);
            if eye >= low || h > low {
                seen.insert(i);
            }
        }
    }
    seen
}

#[test]
fn rays_match_coordinate_oracle_over_mixed_terrain_and_wrapped_seams() {
    let mut random = 314159u32;
    for wrap in [false, true] {
        for _ in 0..4 {
            let mut state = GameState::new(
                Board::new(13, 11, wrap, Terrain::Grassland),
                crate::GameSettings {
                    seed: 0,
                    map_seed: 0,
                    turn_limit: 10,
                    ..Default::default()
                },
            );
            let mut changes = crate::SimRuntime::setup();
            let mut world = state.world_mut(&mut changes);
            for i in 0..143 {
                random = random.wrapping_mul(1664525).wrapping_add(1013904223);
                let p = PlotId::from_index(i);
                if random % 13 == 0 {
                    world.set_natural_wonder(p, c6_core::NaturalWonderKind::new(1));
                    continue;
                }
                if random % 9 == 0 {
                    world.set_terrain(p, Terrain::Mountain, false);
                } else {
                    world.set_terrain(p, Terrain::Grassland, random & 16 != 0);
                    match random % 4 {
                        1 => world.set_feature(p, Feature::Woods),
                        2 => world.set_feature(p, Feature::Rainforest),
                        _ => {}
                    }
                }
            }
            let b = state.board();
            for i in 0..143 {
                let origin = PlotId::from_index(i);
                for radius in 2..=5 {
                    let mut actual = BitSet::new(143);
                    visit_sight(b, origin, radius, |j, _| {
                        actual.insert(j);
                    });
                    let expected = reference(b, origin, radius);
                    assert_eq!(actual, expected, "origin={i} radius={radius} wrap={wrap}");
                }
            }
        }
    }
}

#[test]
fn shared_moves_match_full_refresh() {
    use crate::state::diplomacy::{Deal, Terms};
    use crate::{MatchConfig, SimRuntime, Simulator};
    use c6_core::PlayerId;
    let recipient = PlayerId::new(0);
    let ally = PlayerId::new(1);
    let minor = PlayerId::new(2);
    for owner in [ally, minor] {
        let mut s = Simulator::new_stock(MatchConfig::default())
            .unwrap()
            .snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.add_envoys(recipient, minor, 3);
        w.add_deal(Deal {
            from: recipient,
            to: ally,
            active: true,
            expires: 30,
            terms: Terms {
                alliance: Some(c6_rules::Alliance::Military),
                ..Default::default()
            },
        });
        w.set_alliance_points(recipient, ally, 320);
        let unit = w.state().players().get(owner).unwrap().units[0];
        let mut rt = SimRuntime::live(&s);
        let mut w = s.world_mut(&mut rt);
        super::refresh_all(&mut w);
        let start = w.state().units().get(unit).unwrap().plot;
        let path = w.state().board().geometry().neighbors_raw(start);
        for to in path.into_iter().filter(|p| p.is_some()).chain([start]) {
            w.move_unit(unit, to);
            let mut expected = w.state().clone();
            let mut reference = SimRuntime::rebuild(&expected);
            super::refresh_all(&mut expected.world_mut(&mut reference));
            for id in [owner, recipient, ally, minor] {
                let a = w.state().players().get(id).unwrap();
                let b = expected.players().get(id).unwrap();
                assert_eq!(a.visible, b.visible);
                assert_eq!(a.detection, b.detection);
                assert_eq!(a.discovered, b.discovered);
                assert!(a.remembered == b.remembered);
                assert_eq!(
                    w.runtime().sight_paths[id.index()],
                    reference.sight_paths[id.index()]
                );
            }
            assert_eq!(w.state().diplomacy(), expected.diplomacy());
        }
    }
}

#[test]
fn shared_recruitment_kill_and_transfer_match_fresh_sight() {
    use crate::{MatchConfig, SimRuntime, Simulator};
    use c6_core::PlayerId;
    let mut state = Simulator::new_stock(MatchConfig::default())
        .unwrap()
        .snapshot();
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    let minor = PlayerId::new(2);
    state
        .world_mut(&mut SimRuntime::setup())
        .add_envoys(a, minor, 3);
    let mut rt = SimRuntime::live(&state);
    let mut w = state.world_mut(&mut rt);
    super::refresh_all(&mut w);
    let mut scout = *w
        .state()
        .units()
        .get(w.state().players().get(minor).unwrap().units[0])
        .unwrap();
    scout.kind = c6_core::UnitKind::Scout;
    scout.plot = PlotId::new(0);
    let mut id = scout.id;
    for step in 0..4 {
        let mut w = state.world_mut(&mut rt);
        match step {
            0 => id = w.spawn_unit(scout),
            1 => {
                w.move_unit(id, PlotId::new(1));
                w.transfer_unit(id, b);
            }
            2 => {
                w.remove_unit(id);
                id = w.spawn_unit(scout);
            }
            _ => {
                w.remove_unit(id);
            }
        }
        let mask = c6_core::BitMask64(u64::MAX);
        super::verify_sight(&state, &rt, mask);
    }
}

#[test]
fn a_seam_changes_the_preferred_inward_plot_behind_a_second_ring_hill() {
    // On row five, two east steps from x=10 still land at x=12.
    // The next elevated ray compares that hill to its northern neighbor
    // using a wrapped target at x=0. The nearer inward plot reverses.
    for x in [5, 10] {
        let mut s = GameState::new(
            Board::new(13, 11, true, Terrain::Grassland),
            crate::GameSettings {
                seed: 0,
                map_seed: 0,
                turn_limit: 10,
                ..Default::default()
            },
        );
        let p = |dx: u32, y: u32| PlotId::new(y * 13 + (x + dx) % 13);
        let origin = p(0, 5);
        s.world_mut(&mut crate::SimRuntime::setup())
            .set_terrain(p(2, 5), Terrain::Grassland, true);
        for radius in 3..=5 {
            let mut seen = BitSet::new(143);
            visit_sight(s.board(), origin, radius, |i, _| {
                seen.insert(i);
            });
            assert!(!seen.contains(p(radius, 5).index()));
            assert_eq!(seen.contains(p(radius, 6).index()), x == 5);
            assert_eq!(seen, reference(s.board(), origin, radius));
        }
    }
}

#[test]
fn rainforest_hill_masks_an_equal_mountain_but_not_a_mountain_wonder() {
    // Same offsets as the XP2 Balanced opening. The woods on the inner
    // branch are half-blocked, so the other branch determines visibility.
    let mut s = GameState::new(
        Board::new(11, 11, false, Terrain::Grassland),
        crate::GameSettings {
            seed: 0,
            map_seed: 0,
            turn_limit: 10,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let p = |x: u32, y: u32| PlotId::new(y * 11 + x);
    let origin = p(5, 4);
    let peak = p(5, 7);
    w.set_terrain(origin, Terrain::Grassland, true);
    for hill in [p(5, 5), p(6, 6)] {
        w.set_terrain(hill, Terrain::Plains, true);
        w.set_feature(hill, Feature::Rainforest);
    }
    w.set_feature(p(5, 6), Feature::Woods);
    w.set_terrain(peak, Terrain::Mountain, false);
    let visible = |b: &Board| {
        let mut found = false;
        visit_sight(b, origin, 3, |i, _| found |= i == peak.index());
        found
    };
    assert!(!visible(w.state().board()));
    w.set_terrain(origin, Terrain::Mountain, false);
    assert!(visible(w.state().board()));
    w.set_terrain(origin, Terrain::Grassland, true);
    w.set_natural_wonder(peak, c6_core::NaturalWonderKind::new(1));
    let b = w.state().board();
    assert!(visible(b));
    assert_eq!(super::rays::level(b, peak), 4);
    assert_eq!(
        super::rays::height(
            Terrain::Mountain,
            false,
            Feature::None,
            b.landmark(peak),
            true
        ),
        2
    );
}

#[test]
fn stacked_contacts_follow_layers_then_reversed_arrivals() {
    use crate::{MatchConfig, SimRuntime, Simulator};
    let mut state = Simulator::new_stock(MatchConfig::default())
        .unwrap()
        .snapshot();
    let plot = (0..state.board().plot_count())
        .map(PlotId::from_index)
        .find(|&p| !state.has_any_unit(p))
        .unwrap();
    let mut stack: Vec<_> = state
        .players()
        .iter()
        .filter_map(|(owner, p)| Some((*p.units.first()?, owner)))
        .take(3)
        .collect();
    assert_eq!(stack.len(), 3);
    stack.sort_unstable();
    let mut context = SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for &(id, _) in stack.iter().rev() {
        w.move_unit(id, plot);
    }
    assert_eq!(state.units_at(plot).next(), Some(stack[2].0));
    stack.reverse();
    stack.sort_by_key(|&(id, _)| {
        let layer = state
            .rules()
            .unit(state.units().get(id).unwrap().kind)
            .layer_mask();
        state.unit_layers().position(|l| l == layer).unwrap()
    });
    let mut owners = Vec::new();
    super::contacts::unit_contacts(&state, &context.contacts, plot, |owner| owners.push(owner));
    assert!(
        owners
            .into_iter()
            .eq(stack.into_iter().map(|(_, owner)| owner))
    );
}
