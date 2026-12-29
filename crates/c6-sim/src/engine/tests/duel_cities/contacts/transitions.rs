//! First-ring gains interleaved with placement on the opening Duel board.
use super::*;
use crate::{
    Command, DiplomacyOrder,
    movement::ownership::{self, Source},
};
use c6_core::{ImprovementKind, UnitId};
use c6_state::diplomacy::Levy;

fn seen(game: &Simulator, owner: PlayerId, at: PlotId) -> bool {
    visibility::units::placement_discoveries(game.rules(), &game.state, &game.deltas, owner)
        .contains(at.index())
}

#[test]
fn returned_column_uses_the_first_replacements_sight_before_publication() {
    let (r, i) = stock_rules();
    let (mut sim, at) = field();
    let invalid = shift(at, 2);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_met(ROME, MOHENJO);
    w.add_envoys(ROME, MOHENJO, 3);
    let lead = spawn_unit(r, &mut w, ROME, i.warrior, at, None);
    let other = spawn_unit(r, &mut w, ROME, i.archer, invalid, None);
    w.set_terrain(invalid, Terrain::Mountain, false);
    w.add_levy(Levy {
        commander: ROME,
        city_state: MOHENJO,
        counter_active: true,
        units: vec![lead, other],
        expires: 30,
    });
    publish(&mut sim);
    assert!(!seen(&sim, MOHENJO, at));
    let mut saved = replay(&sim);
    let order = Command::Diplomacy(DiplomacyOrder::ReturnLevy {
        city_state: MOHENJO,
    });
    assert_eq!(
        sim.execute(ROME, order.clone()).unwrap(),
        saved.execute(ROME, order).unwrap()
    );
    assert_eq!(sim.state, saved.state);
    let s = sim.state();
    let g = s.board().geometry();
    let returned = s
        .units()
        .iter()
        .filter(|(_, u)| u.owner == MOHENJO && g.distance(u.plot, at) <= 2)
        .map(|(_, u)| u)
        .collect::<Vec<_>>();
    assert_eq!(returned.len(), 2);
    let archer = returned.iter().find(|u| u.kind == i.archer).unwrap();
    assert_eq!(g.distance(archer.plot, invalid), 1);
    for owner in [ROME, MOHENJO] {
        let p = s.players().get(owner).unwrap();
        assert!(p.detection.contains(archer.plot.index()));
    }
    sim.runtime.verify_matches_rebuild(s).unwrap();
}

#[test]
fn rejected_replacement_never_surveys_or_introduces_a_bystander() {
    let (r, i) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    let victim = spawn_unit(r, &mut w, CHINA, i.warrior, at, None);
    spawn_unit(r, &mut w, BOLOGNA, i.scout, shift(at, 1), None);
    w.set_terrain(at, Terrain::Mountain, false);
    publish(&mut sim);
    let mut saved = replay(&sim);
    for game in [&mut sim, &mut saved] {
        let mut w = game.state.world_mut(&mut game.deltas);
        assert_eq!(
            ownership::change(r, &mut w, victim, ROME, Source::GreatPerson),
            None
        );
        assert!(!seen(game, ROME, at));
        publish(game);
        assert!(!seen(game, ROME, at));
        assert!(!game.state.diplomacy().has_met(ROME, BOLOGNA));
        let next = spawn_unit(
            r,
            &mut game.state.world_mut(&mut game.deltas),
            ROME,
            i.warrior,
            shift(at, 2),
            None,
        );
        publish(game);
        assert!(game.state.diplomacy().has_met(ROME, BOLOGNA));
        assert!(game.runtime.units_at(shift(at, 2)).any(|id| id == next));
        game.runtime.verify_matches_rebuild(game.state()).unwrap();
    }
    assert_eq!(sim.state, saved.state);
}

#[test]
fn annexation_and_outposts_reveal_departing_occupants_in_order() {
    let (r, i) = stock_rules();
    for temporary in [false, true] {
        for first in [false, true] {
            let (mut sim, at) = field();
            let target = shift(at, 1);
            let mut w = sim.state.world_mut(&mut sim.deltas);
            let guard = spawn_unit(r, &mut w, CHINA, i.scout, target, None);
            publish(&mut sim);
            let mut cold = replay(&sim);
            for game in [&mut sim, &mut cold] {
                let city = capital(game.state(), ROME);
                let mut w = game.state.world_mut(&mut game.deltas);
                if !first {
                    w.move_unit(guard, shift(at, 4));
                }
                if temporary {
                    w.set_improvement_by(at, i.fort, Some(ROME));
                    w.set_improvement(at, ImprovementKind::NONE);
                } else {
                    w.claim_plot_for_city(city, at);
                }
                if first {
                    w.move_unit(guard, shift(at, 4));
                }
                assert!(seen(game, ROME, target));
                assert!(
                    !game
                        .state
                        .players()
                        .get(ROME)
                        .unwrap()
                        .discovered
                        .contains(target.index())
                );
                publish(game);
                let p = game.state.players().get(ROME).unwrap();
                assert!(p.discovered.contains(target.index()));
                assert_eq!(p.visible.contains(target.index()), !temporary);
                assert!(!p.detection.contains(target.index()));
                assert_eq!(game.state.diplomacy().has_met(ROME, CHINA), first);
            }
            assert_eq!(sim.state, cold.state);
        }
    }
}

pub(super) fn camouflaged(w: &mut WorldMut<'_>, plot: PlotId) -> UnitId {
    let (r, i) = stock_rules();
    let id = spawn_unit(r, w, CHINA, i.scout, plot, None);
    let camo = r
        .promotions
        .iter()
        .find(|p| p.key == "camouflage")
        .unwrap()
        .kind;
    w.edit_unit(id, |u| {
        u.promotions.insert(camo.index());
    });
    id
}

#[test]
fn a_first_ring_from_a_new_donor_is_shared_without_unit_detection() {
    let (r, i) = stock_rules();
    let (mut sim, at) = field();
    let target = shift(at, 1);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    let guard = camouflaged(&mut w, target);
    w.set_improvement_by(at, i.fort, Some(BOLOGNA));
    publish(&mut sim);
    assert!(!seen(&sim, ROME, target));
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        w.set_met(ROME, BOLOGNA);
        w.add_envoys(ROME, BOLOGNA, 3);
        assert!(seen(game, ROME, target));
        assert!(!seen(game, MOHENJO, target));
        publish(game);
        let exposed = |game: &Simulator| {
            visibility::sees_unit(
                r,
                game.state(),
                game.state.players().get(ROME).unwrap(),
                game.state.units().get(guard).unwrap(),
            )
        };
        assert!(!exposed(game));
        assert!(
            game.state
                .players()
                .get(ROME)
                .unwrap()
                .visible
                .contains(target.index())
        );
        let id = spawn_unit(
            r,
            &mut game.state.world_mut(&mut game.deltas),
            BOLOGNA,
            i.warrior,
            at,
            None,
        );
        publish(game);
        assert!(exposed(game));
        game.state.world_mut(&mut game.deltas).remove_unit(id);
        publish(game);
        assert!(!exposed(game));
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn encampment_edits_change_the_firing_arc_before_the_scout_is_replaced() {
    let (r, i) = stock_rules();
    let (mut sim, at) = field();
    let target = shift(at, 2);
    let city = capital(sim.state(), BOLOGNA);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_met(ROME, BOLOGNA);
    w.add_envoys(ROME, BOLOGNA, 3);
    w.claim_plot_for_city(city, at);
    w.set_feature(shift(at, 1), Feature::Woods);
    economy::complete_item(
        r,
        &mut w,
        &sim.runtime,
        city,
        ProductionItem::District {
            kind: i.encampment,
            plot: at,
        },
    );
    let district = w.state().board().district(at).unwrap();
    let scout = spawn_unit(r, &mut w, BOLOGNA, i.scout, at, None);
    let guard = camouflaged(&mut w, target);
    w.edit_district(district, |d| d.pillaged = true);
    publish(&mut sim);
    assert!(seen(&sim, ROME, target));
    let mut previous = true;
    for (pillaged, hp, active) in [
        (false, 100, true),
        (true, 100, false),
        (false, 0, false),
        (false, 100, true),
    ] {
        let mut cold = replay(&sim);
        for game in [&mut sim, &mut cold] {
            game.state
                .world_mut(&mut game.deltas)
                .edit_district(district, |d| {
                    d.pillaged = pillaged;
                    d.max_hp = hp;
                });

            publish(game);
            let s = game.state();
            for owner in [ROME, BOLOGNA] {
                let p = s.players().get(owner).unwrap();
                assert_eq!(p.visible.contains(target.index()), previous);
                assert_eq!(p.detection.contains(target.index()), previous);
                assert_eq!(
                    visibility::sees_unit(r, s, p, s.units().get(guard).unwrap()),
                    previous
                );
                let mut hit = false;
                visibility::fire_arc(r, s, p, at, 2, false, |j| hit |= j == target.index());
                assert_eq!(hit, active);
            }
            let mut projected = false;
            visibility::projected_sight(r, s, BOLOGNA, scout, at, |p| projected |= p == target);
            assert_eq!(projected, active);
            let mut w = game.state.world_mut(&mut game.deltas);
            w.move_unit(scout, shift(at, -3));
            w.move_unit(scout, at);
            publish(game);
            for id in [ROME, BOLOGNA] {
                let p = game.state.players().get(id).unwrap();
                assert_eq!(p.visible.contains(target.index()), active);
                assert_eq!(p.detection.contains(target.index()), active);
            }
        }
        previous = active;
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn a_border_claim_after_the_scouts_view_cannot_retroactively_make_contact() {
    let (r, i) = stock_rules();
    for before in [true, false] {
        let (mut sim, at) = field();
        let mut cold = replay(&sim);
        let city = capital(sim.state(), CHINA);
        for game in [&mut sim, &mut cold] {
            let mut w = game.state.world_mut(&mut game.deltas);
            if before {
                w.claim_plot_for_city(city, at);
            }
            spawn_unit(r, &mut w, ROME, i.scout, shift(at, 2), None);
            if !before {
                w.claim_plot_for_city(city, at);
            }
            publish(game);
            let p = game.state.players().get(ROME).unwrap();
            assert!(p.visible.contains(at.index()));
            assert_eq!(p.remembered[at.index()].owner(), Some(CHINA));
            assert_eq!(game.state.diplomacy().has_met(ROME, CHINA), before);
        }
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn a_later_claim_is_not_written_into_a_departed_units_fog() {
    let (r, i) = stock_rules();
    let (mut sim, at) = field();
    let mut cold = replay(&sim);
    let city = capital(sim.state(), CHINA);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        let scout = spawn_unit(r, &mut w, ROME, i.scout, shift(at, 2), None);
        w.move_unit(scout, shift(at, 4));
        w.claim_plot_for_city(city, at);
        publish(game);
        let p = game.state.players().get(ROME).unwrap();
        assert!(p.discovered.contains(at.index()));
        assert!(!p.visible.contains(at.index()));
        assert_eq!(p.remembered[at.index()].owner(), None);
        assert!(!game.state.diplomacy().has_met(ROME, CHINA));
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn last_observed_claim_survives_departure_and_a_second_transfer() {
    let (r, ids) = stock_rules();
    for split in [false, true] {
        let (mut sim, at) = field();
        let mut cold = replay(&sim);
        let first = capital(sim.state(), CHINA);
        let next = capital(sim.state(), MOHENJO);
        for game in [&mut sim, &mut cold] {
            let mut w = game.state.world_mut(&mut game.deltas);
            let scout = spawn_unit(r, &mut w, ROME, ids.scout, shift(at, 2), None);
            w.claim_plot_for_city(first, at);
            if split {
                publish(game);
            }
            let mut w = game.state.world_mut(&mut game.deltas);
            w.move_unit(scout, shift(at, 4));
            w.transfer_territory(next, at);
            publish(game);
            let p = game.state.players().get(ROME).unwrap();
            assert!(!p.visible.contains(at.index()));
            assert_eq!(p.remembered[at.index()].owner(), Some(CHINA));
            assert_eq!(game.state.board().owner(at), Some(MOHENJO));
            assert!(!game.state.diplomacy().has_met(ROME, CHINA));
            game.state
                .world_mut(&mut game.deltas)
                .move_unit(scout, shift(at, 2));
            publish(game);
            let p = game.state.players().get(ROME).unwrap();
            assert_eq!(p.remembered[at.index()].owner(), Some(MOHENJO));
            assert!(game.state.diplomacy().has_met(ROME, MOHENJO));
        }
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn cold_placement_replay_refreshes_unrelated_visible_ownership() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let city = capital(sim.state(), ROME);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    spawn_unit(r, &mut w, ROME, ids.scout, at, None);
    publish(&mut sim);
    // A scenario snapshot has no command log for the last annexation.
    sim.state
        .world_mut(&mut DeltaLog::new())
        .claim_plot_for_city(city, at);
    assert_eq!(
        sim.state.players().get(ROME).unwrap().remembered[at.index()].owner(),
        None
    );
    let mut cold = replay(&sim);
    let mut w = cold.state.world_mut(&mut cold.deltas);
    let scout = spawn_unit(r, &mut w, ROME, ids.scout, shift(at, 3), None);
    w.move_unit(scout, shift(at, 4));
    publish(&mut cold);
    assert_eq!(
        cold.state.players().get(ROME).unwrap().remembered[at.index()].owner(),
        Some(ROME)
    );
    cold.runtime.verify_matches_rebuild(cold.state()).unwrap();
}

#[test]
fn shared_detection_ends_at_the_envoy_tie_and_memory_tracks_claim_order() {
    let (r, ids) = stock_rules();
    for claim_first in [false, true] {
        let (mut sim, at) = field();
        let city = capital(sim.state(), MOHENJO);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        w.set_met(ROME, BOLOGNA);
        w.set_met(CHINA, BOLOGNA);
        w.add_envoys(ROME, BOLOGNA, 3);
        spawn_unit(r, &mut w, BOLOGNA, ids.scout, shift(at, 2), None);
        publish(&mut sim);
        assert!(
            sim.state
                .players()
                .get(ROME)
                .unwrap()
                .detection
                .contains(at.index())
        );
        let mut cold = replay(&sim);
        for game in [&mut sim, &mut cold] {
            let mut w = game.state.world_mut(&mut game.deltas);
            if claim_first {
                w.claim_plot_for_city(city, at);
            }
            diplomacy::influence::grant(r, &mut w, CHINA, BOLOGNA, 3);
            if !claim_first {
                w.claim_plot_for_city(city, at);
            }
            publish(game);
            let p = game.state.players().get(ROME).unwrap();
            assert!(!p.visible.contains(at.index()));
            assert!(!p.detection.contains(at.index()));
            assert_eq!(
                p.remembered[at.index()].owner(),
                claim_first.then_some(MOHENJO)
            );
            assert!(!game.state.diplomacy().has_met(ROME, MOHENJO));
            let mut w = game.state.world_mut(&mut game.deltas);
            diplomacy::influence::grant(r, &mut w, ROME, BOLOGNA, 1);
            w.claim_plot_for_city(city, shift(at, -1));
            publish(game);
            let p = game.state.players().get(ROME).unwrap();
            assert!(p.detection.contains(at.index()));
            assert_eq!(p.remembered[at.index()].owner(), Some(MOHENJO));
            assert!(game.state.diplomacy().has_met(ROME, MOHENJO));
        }
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn replacing_the_patron_returns_a_levy_before_sharing_and_then_tracks_its_departure() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let site = shift(at, 2);
    let city = capital(sim.state(), MOHENJO);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_met(ROME, BOLOGNA);
    w.set_met(CHINA, BOLOGNA);
    w.add_envoys(ROME, BOLOGNA, 3);
    let scout = spawn_unit(r, &mut w, ROME, ids.scout, site, None);
    w.add_levy(Levy {
        commander: ROME,
        city_state: BOLOGNA,
        counter_active: true,
        units: vec![scout],
        expires: 30,
    });
    publish(&mut sim);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        diplomacy::influence::grant(r, &mut w, CHINA, BOLOGNA, 4);
        let returned = w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.owner == BOLOGNA && u.plot == site)
            .unwrap()
            .0;
        w.claim_plot_for_city(city, at);
        w.move_unit(returned, shift(at, 4));
        publish(game);
        for (viewer, owner) in [
            (ROME, None),
            (CHINA, Some(MOHENJO)),
            (BOLOGNA, Some(MOHENJO)),
        ] {
            let p = game.state.players().get(viewer).unwrap();
            assert!(!p.visible.contains(at.index()));
            // The commander's original scout was destroyed. The city's
            // replacement merely moved, withdrawing its far detection.
            assert_eq!(p.detection.contains(at.index()), viewer == ROME);
            assert_eq!(p.remembered[at.index()].owner(), owner);
            assert!(p.detection.contains(shift(at, 4).index()));
        }
        game.runtime.verify_matches_rebuild(game.state()).unwrap();
    }
    assert_eq!(sim.state, cold.state);
}

mod terrain;
