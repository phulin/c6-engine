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

fn camouflaged(w: &mut WorldMut<'_>, plot: PlotId) -> UnitId {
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
fn disabled_encampment_loses_the_shared_sightline_and_the_observed_firing_arc() {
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
    assert!(!seen(&sim, ROME, target));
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
            if active {
                assert!(seen(game, ROME, target));
            }
            publish(game);
            let s = game.state();
            for owner in [ROME, BOLOGNA] {
                let p = s.players().get(owner).unwrap();
                assert_eq!(p.visible.contains(target.index()), active);
                assert_eq!(p.detection.contains(target.index()), active);
                assert_eq!(
                    visibility::sees_unit(r, s, p, s.units().get(guard).unwrap()),
                    active
                );
                let mut hit = false;
                visibility::fire_arc(r, s, p, at, 2, false, |j| hit |= j == target.index());
                assert_eq!(hit, active);
            }
            let mut projected = false;
            visibility::projected_sight(r, s, BOLOGNA, scout, at, |p| projected |= p == target);
            assert_eq!(projected, active);
        }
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
