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
fn closing_a_ray_before_or_after_a_transient_arrival_changes_first_contact() {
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
            assert_eq!(game.state.diplomacy().has_met(ROME, CHINA), !close_first);
            game.runtime.verify_matches_rebuild(game.state()).unwrap();
        }
        assert_eq!(sim.state, cold.state);
    }
}
