//! First-ring gains interleaved with placement on the opening Duel board.
use super::*;
use crate::state::diplomacy::Levy;
use crate::{
    Command, DiplomacyOrder,
    movement::ownership::{self, Source},
};
use c6_core::UnitKind;
use c6_core::{ImprovementKind, UnitId};

fn seen(game: &Simulator, owner: PlayerId, at: PlotId) -> bool {
    game.state
        .players()
        .get(owner)
        .unwrap()
        .discovered
        .contains(at.index())
}

#[test]
fn returned_column_uses_the_first_replacements_sight_immediately() {
    let (mut sim, at) = field();
    let invalid = shift(at, 2);
    let mut w = sim.world_mut();
    w.set_met(ROME, MOHENJO);
    w.add_envoys(ROME, MOHENJO, 3);
    let lead = spawn_unit(&mut w, ROME, UnitKind::Warrior, at, None);
    let other = spawn_unit(&mut w, ROME, UnitKind::Archer, invalid, None);
    w.set_terrain(invalid, Terrain::Mountain, false);
    w.add_levy(Levy {
        commander: ROME,
        city_state: MOHENJO,
        counter_active: true,
        units: vec![lead, other],
        expires: 30,
    });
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
    let archer = returned
        .iter()
        .find(|u| u.kind == UnitKind::Archer)
        .unwrap();
    assert_eq!(g.distance(archer.plot, invalid), 1);
    for owner in [ROME, MOHENJO] {
        let p = s.players().get(owner).unwrap();
        assert!(p.detection.contains(archer.plot.index()));
    }
}

#[test]
fn rejected_replacement_never_surveys_or_introduces_a_bystander() {
    let (mut sim, at) = field();
    let mut w = sim.world_mut();
    let victim = spawn_unit(&mut w, CHINA, UnitKind::Warrior, at, None);
    spawn_unit(&mut w, BOLOGNA, UnitKind::Scout, shift(at, 1), None);
    w.set_terrain(at, Terrain::Mountain, false);
    let mut saved = replay(&sim);
    for game in [&mut sim, &mut saved] {
        let mut w = game.world_mut();
        assert_eq!(
            ownership::change(&mut w, victim, ROME, Source::GreatPerson),
            None
        );
        assert!(!seen(game, ROME, at));
        assert!(!seen(game, ROME, at));
        assert!(!game.state.diplomacy().has_met(ROME, BOLOGNA));
        let next = spawn_unit(
            &mut game.world_mut(),
            ROME,
            UnitKind::Warrior,
            shift(at, 2),
            None,
        );
        assert!(game.state.diplomacy().has_met(ROME, BOLOGNA));
        assert!(game.state.units_at(shift(at, 2)).any(|id| id == next));
    }
    assert_eq!(sim.state, saved.state);
}

#[test]
fn annexation_and_outposts_reveal_departing_occupants_in_order() {
    for temporary in [false, true] {
        for first in [false, true] {
            let (mut sim, at) = field();
            let target = shift(at, 1);
            let mut w = sim.world_mut();
            let guard = spawn_unit(&mut w, CHINA, UnitKind::Scout, target, None);
            let mut cold = replay(&sim);
            for game in [&mut sim, &mut cold] {
                let city = capital(game.state(), ROME);
                let mut w = game.world_mut();
                if !first {
                    w.move_unit(guard, shift(at, 4));
                }
                if temporary {
                    w.set_improvement_by(at, ImprovementKind::Fort, Some(ROME));
                    w.set_improvement(at, ImprovementKind::NONE);
                } else {
                    w.claim_plot_for_city(city, at);
                }
                if first {
                    w.move_unit(guard, shift(at, 4));
                }
                assert!(seen(game, ROME, target));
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
    let r = stock_rules();
    let id = spawn_unit(w, CHINA, UnitKind::Scout, plot, None);
    let camo = r
        .promotions
        .iter()
        .find(|p| p.key == "camouflage")
        .unwrap()
        .kind;
    w.grant_unit_promotion(id, camo.index());
    id
}

#[test]
fn a_first_ring_from_a_new_donor_is_shared_without_unit_detection() {
    let (mut sim, at) = field();
    let target = shift(at, 1);
    let mut w = sim.world_mut();
    let guard = camouflaged(&mut w, target);
    w.set_improvement_by(at, ImprovementKind::Fort, Some(BOLOGNA));
    assert!(!seen(&sim, ROME, target));
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.world_mut();
        w.set_met(ROME, BOLOGNA);
        w.add_envoys(ROME, BOLOGNA, 3);
        assert!(seen(game, ROME, target));
        assert!(!seen(game, MOHENJO, target));
        let exposed = |game: &Simulator| {
            visibility::sees_unit(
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
        let id = spawn_unit(&mut game.world_mut(), BOLOGNA, UnitKind::Warrior, at, None);
        assert!(exposed(game));
        game.world_mut().remove_unit(id);
        assert!(!exposed(game));
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn encampment_edits_change_the_firing_arc_before_the_scout_is_replaced() {
    let (mut sim, at) = field();
    let target = shift(at, 2);
    let city = capital(sim.state(), BOLOGNA);
    let mut w = sim.world_mut();
    w.set_met(ROME, BOLOGNA);
    w.add_envoys(ROME, BOLOGNA, 3);
    w.claim_plot_for_city(city, at);
    w.set_feature(shift(at, 1), Feature::Woods);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Encampment,
            plot: at,
        },
    );
    let district = w.state().board().district(at).unwrap();
    let scout = spawn_unit(&mut w, BOLOGNA, UnitKind::Scout, at, None);
    let guard = camouflaged(&mut w, target);
    w.set_district_pillaged(district, true);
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
            game.world_mut().set_district_pillaged(district, pillaged);
            game.world_mut().set_district_max_hp(district, hp);

            let s = game.state();
            for owner in [ROME, BOLOGNA] {
                let p = s.players().get(owner).unwrap();
                assert_eq!(p.visible.contains(target.index()), previous);
                assert_eq!(p.detection.contains(target.index()), previous);
                assert_eq!(
                    visibility::sees_unit(s, p, s.units().get(guard).unwrap()),
                    previous
                );
                let mut hit = false;
                visibility::fire_arc(s, p, at, 2, false, |j| hit |= j == target.index());
                assert_eq!(hit, active);
            }
            let mut projected = false;
            visibility::projected_sight(s, BOLOGNA, scout, at, |p| projected |= p == target);
            assert_eq!(projected, active);
            let mut w = game.world_mut();
            w.move_unit(scout, shift(at, -3));
            w.move_unit(scout, at);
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
    for before in [true, false] {
        let (mut sim, at) = field();
        let mut cold = replay(&sim);
        let city = capital(sim.state(), CHINA);
        for game in [&mut sim, &mut cold] {
            let mut w = game.world_mut();
            if before {
                w.claim_plot_for_city(city, at);
            }
            spawn_unit(&mut w, ROME, UnitKind::Scout, shift(at, 2), None);
            if !before {
                w.claim_plot_for_city(city, at);
            }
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
    let (mut sim, at) = field();
    let mut cold = replay(&sim);
    let city = capital(sim.state(), CHINA);
    for game in [&mut sim, &mut cold] {
        let mut w = game.world_mut();
        let scout = spawn_unit(&mut w, ROME, UnitKind::Scout, shift(at, 2), None);
        w.move_unit(scout, shift(at, 4));
        w.claim_plot_for_city(city, at);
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
    for split in [false, true] {
        let (mut sim, at) = field();
        let mut cold = replay(&sim);
        let first = capital(sim.state(), CHINA);
        let next = capital(sim.state(), MOHENJO);
        for game in [&mut sim, &mut cold] {
            let mut w = game.world_mut();
            let scout = spawn_unit(&mut w, ROME, UnitKind::Scout, shift(at, 2), None);
            w.claim_plot_for_city(first, at);
            if split {}
            let mut w = game.world_mut();
            w.move_unit(scout, shift(at, 4));
            w.transfer_territory(next, at);
            let p = game.state.players().get(ROME).unwrap();
            assert!(!p.visible.contains(at.index()));
            assert_eq!(p.remembered[at.index()].owner(), Some(CHINA));
            assert_eq!(game.state.board().owner(at), Some(MOHENJO));
            assert!(!game.state.diplomacy().has_met(ROME, CHINA));
            game.world_mut().move_unit(scout, shift(at, 2));
            let p = game.state.players().get(ROME).unwrap();
            assert_eq!(p.remembered[at.index()].owner(), Some(MOHENJO));
            assert!(game.state.diplomacy().has_met(ROME, MOHENJO));
        }
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn cold_placement_replay_refreshes_unrelated_visible_ownership() {
    let (mut sim, at) = field();
    let city = capital(sim.state(), ROME);
    let mut w = sim.world_mut();
    spawn_unit(&mut w, ROME, UnitKind::Scout, at, None);
    // A scenario snapshot has no command log for the last annexation.
    sim.state
        .world_mut(&mut crate::SimRuntime::setup())
        .claim_plot_for_city(city, at);
    assert_eq!(
        sim.state.players().get(ROME).unwrap().remembered[at.index()].owner(),
        None
    );
    let mut cold = replay(&sim);
    let mut w = cold.world_mut();
    let scout = spawn_unit(&mut w, ROME, UnitKind::Scout, shift(at, 3), None);
    w.move_unit(scout, shift(at, 4));
    assert_eq!(
        cold.state.players().get(ROME).unwrap().remembered[at.index()].owner(),
        Some(ROME)
    );
}

#[test]
fn shared_detection_ends_at_the_envoy_tie_and_memory_tracks_claim_order() {
    for claim_first in [false, true] {
        let (mut sim, at) = field();
        let city = capital(sim.state(), MOHENJO);
        let mut w = sim.world_mut();
        w.set_met(ROME, BOLOGNA);
        w.set_met(CHINA, BOLOGNA);
        w.add_envoys(ROME, BOLOGNA, 3);
        spawn_unit(&mut w, BOLOGNA, UnitKind::Scout, shift(at, 2), None);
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
            let mut w = game.world_mut();
            if claim_first {
                w.claim_plot_for_city(city, at);
            }
            diplomacy::influence::grant(&mut w, CHINA, BOLOGNA, 3);
            if !claim_first {
                w.claim_plot_for_city(city, at);
            }
            let p = game.state.players().get(ROME).unwrap();
            assert!(!p.visible.contains(at.index()));
            assert!(!p.detection.contains(at.index()));
            assert_eq!(
                p.remembered[at.index()].owner(),
                claim_first.then_some(MOHENJO)
            );
            assert!(!game.state.diplomacy().has_met(ROME, MOHENJO));
            let mut w = game.world_mut();
            diplomacy::influence::grant(&mut w, ROME, BOLOGNA, 1);
            w.claim_plot_for_city(city, shift(at, -1));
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
    let (mut sim, at) = field();
    let site = shift(at, 2);
    let city = capital(sim.state(), MOHENJO);
    let mut w = sim.world_mut();
    w.set_met(ROME, BOLOGNA);
    w.set_met(CHINA, BOLOGNA);
    w.add_envoys(ROME, BOLOGNA, 3);
    let scout = spawn_unit(&mut w, ROME, UnitKind::Scout, site, None);
    w.add_levy(Levy {
        commander: ROME,
        city_state: BOLOGNA,
        counter_active: true,
        units: vec![scout],
        expires: 30,
    });
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.world_mut();
        diplomacy::influence::grant(&mut w, CHINA, BOLOGNA, 4);
        let returned = w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.owner == BOLOGNA && u.plot == site)
            .unwrap()
            .0;
        w.claim_plot_for_city(city, at);
        w.move_unit(returned, shift(at, 4));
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
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn retainers_inherits_an_apostles_arrival_only_from_an_existing_garrison_requirement() {
    for (leader, bonus) in [(c6_rules::Leader::Shaka, 1), (c6_rules::Leader::Trajan, 0)] {
        let (mut sim, at) = field();
        let city = capital(sim.state(), ROME);
        let center = sim.state().cities().get(city).unwrap().plot;
        let mut w = sim.world_mut();
        w.set_leader(ROME, Some(leader));
        let apostle = spawn_unit(&mut w, ROME, UnitKind::Apostle, at, None);
        w.move_unit(apostle, center);
        crate::engine::arrivals::arrive(&mut w, Some((apostle, ROME)), Some(at), center);
        let before = crate::economy::city_net_amenities(w.state(), city);
        w.add_active_policy(ROME, c6_core::PolicyKind::Retainers);
        assert_eq!(
            crate::economy::city_net_amenities(w.state(), city) - before,
            bonus
        );
    }
}

#[test]
fn returning_a_garrison_keeps_retainers_until_the_commanders_next_combat_move() {
    let (mut sim, at) = field();
    let city = capital(sim.state(), ROME);
    let center = sim.state().cities().get(city).unwrap().plot;
    let mut w = sim.world_mut();
    for plot in w
        .state()
        .board()
        .geometry()
        .neighborhood(center, 5)
        .collect::<Vec<_>>()
    {
        w.set_plot_discovered(BOLOGNA, plot, true);
    }
    let before = crate::economy::city_net_amenities(w.state(), city);
    w.add_active_policy(ROME, c6_core::PolicyKind::Retainers);
    let guard = spawn_unit(&mut w, ROME, UnitKind::Archer, center, None);
    let soldier = spawn_unit(&mut w, ROME, UnitKind::Warrior, at, None);
    let bonus = |s: &GameState| crate::economy::city_net_amenities(s, city) - before;
    assert_eq!(bonus(w.state()), 1);
    ownership::change(&mut w, guard, BOLOGNA, Source::Recall).unwrap();
    assert_eq!(bonus(w.state()), 1);
    let next = shift(at, 1);
    w.move_unit(soldier, next);
    crate::engine::arrivals::arrive(&mut w, Some((soldier, ROME)), Some(at), next);
    assert_eq!(bonus(w.state()), 0);
}

mod terrain;
