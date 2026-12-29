//! Compare one sight publication to publication after every terrain,
//! donor and placement change. Check the restored runtime independently.
use super::*;

#[test]
fn transient_donor_sees_only_the_open_ray_and_remembers_the_last_observed_ground() {
    let (r, i) = stock_rules();
    for open_first in [false, true] {
        let (mut sim, at) = field();
        let blocker = shift(at, 1);
        let target = shift(at, 2);
        let away = shift(at, -3);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        w.set_met(ROME, BOLOGNA);
        w.set_met(CHINA, BOLOGNA);
        w.set_feature(blocker, Feature::Woods);
        let donor = spawn_unit(r, &mut w, BOLOGNA, i.scout, away, None);
        let guard = camouflaged(&mut w, target);
        publish(&mut sim);
        let mut cold = replay(&sim);
        let mut separate = replay(&sim);
        for (game, immediate) in [(&mut sim, false), (&mut cold, false), (&mut separate, true)] {
            let flush = |g: &mut Simulator| {
                if immediate {
                    publish(g)
                }
            };
            game.state.world_mut(&mut game.deltas).move_unit(donor, at);
            flush(game);
            diplomacy::influence::grant(
                r,
                &mut game.state.world_mut(&mut game.deltas),
                ROME,
                BOLOGNA,
                3,
            );
            flush(game);
            if open_first {
                game.state
                    .world_mut(&mut game.deltas)
                    .set_feature(blocker, Feature::None);
                flush(game);
                // Clearing the forest updates memory. The scout keeps
                // its previous sight until placement runs again.
                assert!(!seen(game, ROME, target));
                game.state
                    .world_mut(&mut game.deltas)
                    .move_unit(donor, away);
                flush(game);
                game.state.world_mut(&mut game.deltas).move_unit(donor, at);
                flush(game);
                assert!(seen(game, ROME, target));
                if immediate {
                    let p = game.state.players().get(ROME).unwrap();
                    assert!(p.detection.contains(target.index()));
                    assert!(visibility::sees_unit(
                        r,
                        game.state(),
                        p,
                        game.state.units().get(guard).unwrap()
                    ));
                }
            }
            game.state
                .world_mut(&mut game.deltas)
                .move_unit(donor, away);
            flush(game);
            let mut w = game.state.world_mut(&mut game.deltas);
            if !open_first {
                w.set_feature(blocker, Feature::None);
            }
            w.set_terrain(blocker, Terrain::Plains, true);
            w.set_terrain(target, Terrain::Plains, true);
            assert_eq!(seen(game, ROME, target), open_first);
            publish(game);
            let p = game.state.players().get(ROME).unwrap();
            assert!(!p.visible.contains(target.index()));
            assert!(!p.detection.contains(target.index()));
            assert_eq!(p.discovered.contains(target.index()), open_first);
            assert_eq!(game.state.diplomacy().has_met(ROME, CHINA), open_first);
            let memory = p.remembered[blocker.index()];
            assert_eq!(
                memory.feature,
                if open_first {
                    Feature::None
                } else {
                    Feature::Woods
                }
            );
            assert_eq!((memory.terrain, memory.hills), (Terrain::Grassland, false));
            if open_first {
                let m = p.remembered[target.index()];
                assert_eq!((m.terrain, m.hills), (Terrain::Grassland, false));
            }
            game.runtime.verify_matches_rebuild(game.state()).unwrap();
        }
        assert_eq!(sim.state, cold.state);
        for id in [ROME, BOLOGNA, CHINA] {
            let p = sim.state.players().get(id).unwrap();
            let expected = separate.state.players().get(id).unwrap();
            assert_eq!(p.discovered, expected.discovered);
            assert_eq!(p.visible, expected.visible);
            assert_eq!(p.detection, expected.detection);
            assert_eq!(p.remembered, expected.remembered);
        }
    }
}

#[test]
fn closing_a_ray_before_a_transient_arrival_preserves_the_stationary_rivals_view() {
    let (r, i) = stock_rules();
    for close_first in [true, false] {
        let (mut sim, at) = field();
        let blocker = shift(at, 1);
        let target = shift(at, 2);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        let scout = spawn_unit(r, &mut w, ROME, i.scout, shift(at, -3), None);
        let rival = spawn_unit(r, &mut w, CHINA, i.warrior, target, None);
        publish(&mut sim);
        let mut cold = replay(&sim);
        for game in [&mut sim, &mut cold] {
            let mut w = game.state.world_mut(&mut game.deltas);
            if close_first {
                w.set_terrain(blocker, Terrain::Grassland, true);
            }
            w.move_unit(scout, at);
            if !close_first {
                w.set_terrain(blocker, Terrain::Grassland, true);
            }
            w.move_unit(rival, shift(at, 4));
            w.remove_unit(scout);
            assert_eq!(seen(game, ROME, target), !close_first);
            publish(game);
            let p = game.state.players().get(ROME).unwrap();
            assert_eq!(p.discovered.contains(target.index()), !close_first);
            assert!(!p.visible.contains(target.index()));
            assert!(p.remembered[blocker.index()].hills);
            // China placed the warrior before the hill appeared. UnitMoved
            // introduces the scout to that stationary observer even when
            // Rome cannot see through the hill on its own placement.
            assert!(game.state.diplomacy().has_met(ROME, CHINA));
            game.runtime.verify_matches_rebuild(game.state()).unwrap();
        }
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn district_assignment_and_alliance_expulsion_straddle_shared_sight() {
    use c6_state::{
        diplomacy::{Deal, Terms},
        espionage::{Assignment, Mission, Spy, Station},
    };
    let (r, i) = stock_rules();
    for share_first in [false, true] {
        let (mut sim, at) = field();
        let city = capital(sim.state(), CHINA);
        let target = shift(at, 2);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        w.set_met(ROME, CHINA);
        w.claim_plot_for_city(city, at);
        economy::complete_item(
            r,
            &mut w,
            &sim.runtime,
            city,
            ProductionItem::District {
                kind: i.campus,
                plot: at,
            },
        );
        w.edit_spies(ROME, |spies| {
            spies.push(Some(Spy {
                station: Some(Station {
                    city,
                    owner: CHINA,
                    assignment: None,
                }),
                ..Default::default()
            }))
        });
        publish(&mut sim);
        let mut cold = replay(&sim);
        for game in [&mut sim, &mut cold] {
            let mut w = game.state.world_mut(&mut game.deltas);
            w.edit_spies(ROME, |spies| {
                spies[0]
                    .as_mut()
                    .unwrap()
                    .station
                    .as_mut()
                    .unwrap()
                    .assignment = Some(Assignment {
                    mission: Mission::StealTechBoost,
                    completes: 20,
                    siphon: 0,
                })
            });
            if share_first {
                w.set_emergency_access(ROME, CHINA, true);
            }
            w.add_deal(Deal {
                from: ROME,
                to: CHINA,
                active: true,
                expires: 30,
                terms: Terms {
                    alliance: Some(c6_rules::Alliance::Military),
                    ..Default::default()
                },
            });
            if !share_first {
                w.set_alliance_points(ROME, CHINA, 320);
            }
            w.set_terrain(target, Terrain::Plains, false);
            assert!(seen(game, ROME, target));
            assert_eq!(seen(game, CHINA, target), share_first);
            publish(game);
            for id in [ROME, CHINA] {
                let p = game.state.players().get(id).unwrap();
                assert_eq!(
                    p.discovered.contains(target.index()),
                    id == ROME || share_first
                );
                assert!(!p.visible.contains(target.index()));
                assert!(!p.detection.contains(target.index()));
                if id == ROME || share_first {
                    assert_eq!(p.remembered[target.index()].terrain, Terrain::Grassland);
                }
            }
            let spy = game.state.players().get(ROME).unwrap().espionage.spies[0].unwrap();
            assert_eq!(spy.station.unwrap().city, capital(game.state(), ROME));
            game.runtime.verify_matches_rebuild(game.state()).unwrap();
        }
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn envoy_map_uses_placed_sight_even_if_woods_were_cleared_before_the_grant() {
    let (r, i) = stock_rules();
    let (mut sim, at) = field();
    let target = shift(at, 2);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_met(ROME, BOLOGNA);
    w.set_feature(shift(at, 1), Feature::Woods);
    let scout = spawn_unit(r, &mut w, BOLOGNA, i.scout, at, None);
    let guard = camouflaged(&mut w, target);
    publish(&mut sim);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        w.set_feature(shift(at, 1), Feature::None);
        diplomacy::influence::grant(r, &mut w, ROME, BOLOGNA, 3);
        assert!(!seen(game, ROME, target));
        publish(game);
        assert!(!game.state.diplomacy().has_met(ROME, CHINA));
        assert!(!seen(game, ROME, target));
        let mut restored = replay(game);
        for game in [game, &mut restored] {
            let mut w = game.state.world_mut(&mut game.deltas);
            w.move_unit(scout, shift(at, -3));
            w.move_unit(scout, at);
            publish(game);
            let p = game.state.players().get(ROME).unwrap();
            assert!(visibility::sees_unit(
                r,
                game.state(),
                p,
                game.state.units().get(guard).unwrap()
            ));
            assert!(game.state.diplomacy().has_met(ROME, CHINA));
            game.runtime.verify_matches_rebuild(game.state()).unwrap();
        }
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn construction_after_departure_refreshes_only_the_improvement_report() {
    let (r, i) = stock_rules();
    let (mut sim, at) = field();
    let mut cold = replay(&sim);
    let mut separate = replay(&sim);
    for (game, immediate) in [(&mut sim, false), (&mut cold, false), (&mut separate, true)] {
        let scout = spawn_unit(
            r,
            &mut game.state.world_mut(&mut game.deltas),
            ROME,
            i.scout,
            at,
            None,
        );
        if immediate {
            publish(game);
        }
        game.state
            .world_mut(&mut game.deltas)
            .move_unit(scout, shift(at, 4));
        if immediate {
            publish(game);
        }
        let mut w = game.state.world_mut(&mut game.deltas);
        w.set_feature(at, Feature::Woods);
        w.set_improvement(at, i.farm);
        w.set_improvement_pillaged(at, true);
        w.set_improvement(at, ImprovementKind::NONE);
        publish(game);
        let p = game.state.players().get(ROME).unwrap();
        assert!(!p.visible.contains(at.index()));
        let m = p.remembered[at.index()];
        assert_eq!(m.feature, Feature::None);
        assert_eq!(m.improvement, i.farm);
        assert!(!m.improvement_pillaged);
        let other = game.state.players().get(CHINA).unwrap();
        assert!(!other.discovered.contains(at.index()));
        assert!(other.remembered[at.index()].improvement.is_none());
        game.runtime.verify_matches_rebuild(game.state()).unwrap();
    }
    assert_eq!(sim.state, cold.state);
    assert_eq!(sim.state, separate.state);
}
