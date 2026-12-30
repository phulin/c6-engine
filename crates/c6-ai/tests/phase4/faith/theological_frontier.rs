//! Forward and reverse comparisons share the live Duel and the same
//! religious layer. Only the hypothetical comparisons restrict support.
use super::*;
use c6_core::{BuildingKind, UnitKind};
use c6_rules::training::Training;
use c6_sim::combat::occupation::Action as Occupation;

#[test]
fn peaceful_debate_uses_the_carried_faith_and_the_defense_tile_for_inquisition() {
    let r = stock_rules();
    let inquisitor = r
        .units
        .iter()
        .find(|d| d.flags.requires_inquisition)
        .unwrap()
        .kind;
    let (mut sim, (a, d, same)) = position(|w, _, _, ours, theirs| {
        let card = r
            .policies
            .iter()
            .find(|d| d.key == "inquisition")
            .unwrap()
            .kind;
        w.edit_player(A, |player| player.active_policies_mut().push(card));
        let a = religious(w, A, inquisitor, WEST, ours, 100);
        let same = religious(w, B, UnitKind::Apostle, SITE, ours, 100);
        let d = religious(w, B, UnitKind::Apostle, SITE, theirs, 100);
        w.edit_unit(d, |u| {
            u.promotions.insert(promotion("debater").index());
        });
        (a, d, same)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let q = v
        .projected_attack(a, AttackMode::Theological, SITE)
        .unwrap();
    assert_eq!(q.target, CombatTarget::Unit(d));
    assert_eq!(q.forecast.attacker_strength, 75 + 35 + 15);
    assert_eq!(
        v.iter_legal_attacks(a).collect::<Vec<_>>()[0].forecast,
        q.forecast
    );
    assert!(
        v.own_unit(a)
            .and_then(|u| v.forecast_return_at(a, same, u.plot))
            .is_none()
    );
    assert_eq!(
        v.own_unit(a)
            .and_then(|u| v.forecast_return_at(a, d, u.plot))
            .unwrap()
            .attacker_strength,
        130
    );
    let before = sim.state().units().get(a).unwrap().charges;
    replay(&mut sim, strike(a, SITE));
    let survivor = sim.state().units().get(a).unwrap();
    assert_eq!(survivor.plot, WEST);
    assert!(survivor.has_moved && survivor.movement.is_zero() && !survivor.eligible_to_heal);
    assert_eq!((survivor.charges, survivor.attacks_remaining), (before, 0));
}

#[test]
fn projected_defense_leaves_the_source_site_and_gains_destination_fortification() {
    let r = stock_rules();
    let (sim, (defender, rival)) = position(|w, _, _, ours, theirs| {
        let wall = r
            .improvements
            .iter()
            .find(|d| d.key == "great_wall")
            .unwrap();
        w.set_improvement(WEST, wall.kind);
        let defender = religious(w, A, UnitKind::Apostle, SITE, theirs, 100);
        let rival = religious(w, B, UnitKind::Apostle, PlotId::new(495), ours, 100);
        let guru = r.units.iter().find(|d| d.religious_heal > 0).unwrap().kind;
        let guide = religious(w, A, guru, EAST, theirs, 100);
        w.edit_unit_grants(guide, |g| g.training.insert(Training::GuruGuidance));
        (defender, rival)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let current = v
        .own_unit(defender)
        .and_then(|u| v.forecast_return_at(defender, rival, u.plot))
        .unwrap();
    let advanced = v.forecast_return_at(defender, rival, WEST).unwrap();
    assert_eq!(current.defender_strength, 110 + 5 + 2);
    assert_eq!(advanced.defender_strength, 110 + 6);
    assert_eq!(current.attacker_strength, advanced.attacker_strength);
}

#[test]
fn exact_preview_counts_a_fogged_site_and_guide_but_planning_uses_observed_support() {
    let r = stock_rules();
    let (sim, (a, d)) = position(|w, _, _, ours, theirs| {
        let a = religious(w, A, UnitKind::Apostle, PlotId::new(495), theirs, 100);
        let d = religious(w, B, UnitKind::Apostle, WEST, ours, 100);
        let kind = r.units.iter().find(|d| d.religious_heal > 0).unwrap().kind;
        let guru = religious(w, B, kind, SITE, ours, 100);
        w.edit_unit_grants(guru, |g| g.training.insert(Training::GuruGuidance));
        (a, d)
    });
    let visible = PlayerView::from_simulator(&sim, A).unwrap();
    let exact = visible
        .iter_legal_attacks(a)
        .collect::<Vec<_>>()
        .into_iter()
        .find(|x| x.target == CombatTarget::Unit(d))
        .unwrap()
        .forecast;
    assert_eq!(
        visible
            .projected_attack(a, AttackMode::Theological, WEST)
            .unwrap()
            .forecast,
        exact
    );
    let faith =
        (economy::district_adjacency_yields(r, sim.state(), c6_core::DistrictKind::HolySite, SITE)
            .faith
            + r.building(BuildingKind::Shrine).yields.faith
            + r.building(BuildingKind::Temple).yields.faith)
            / 100;
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .update_player_sight(A, |p, _, _| {
            p.visible.remove(SITE.index());
        });
    let fog = Simulator::from_snapshot(s);
    let v = PlayerView::from_simulator(&fog, A).unwrap();
    let restricted = v
        .projected_attack(a, AttackMode::Theological, WEST)
        .unwrap()
        .forecast;
    assert_eq!(
        v.iter_legal_attacks(a).collect::<Vec<_>>()[0].forecast,
        exact
    );
    assert_eq!(
        exact.defender_strength - restricted.defender_strength,
        faith + 5 + 2
    );
    assert!(restricted.defender_damage > exact.defender_damage);
}

#[test]
fn martyr_on_attack_loses_carried_pressure_before_the_winners_conversion() {
    let (mut sim, (a, d, city, ours, theirs)) = position(|w, city, _, ours, theirs| {
        let a = religious(w, A, UnitKind::Apostle, WEST, theirs, 1);
        let d = religious(w, B, UnitKind::Apostle, SITE, ours, 100);
        w.edit_unit(a, |u| {
            u.promotions.insert(promotion("martyr").index());
        });
        w.edit_city(city, |c| c.add_pressure_q8(theirs, 251 * 256 + 13));
        (a, d, city, ours, theirs)
    });
    let previous = sim.state().cities().get(city).unwrap().pressure_q8(ours);
    replay(&mut sim, strike(a, SITE));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.pressure_q8(theirs), 256 + 13);
    assert_eq!(c.pressure_q8(ours), previous + 250 * 256);
    assert!(sim.state().units().get(a).is_none());
    assert_eq!(sim.state().units().get(d).unwrap().plot, SITE);
    assert!(
        sim.state()
            .cities()
            .iter()
            .any(|(_, c)| c.owner == A && c.works.iter().any(|x| x.creator == a))
    );
}

#[test]
fn a_minor_condemns_a_foreign_founders_faith_without_spreading_its_city_majority() {
    let (mut sim, (guard, victim, city, ours, theirs)) = position(|w, city, _, ours, theirs| {
        let minor = w
            .state()
            .players()
            .iter()
            .find(|(_, p)| p.kind == PlayerKind::CityState)
            .unwrap()
            .0;
        let guard = spawn_at(w, minor, UnitKind::Warrior, SITE);
        let victim = religious(w, B, UnitKind::Missionary, SITE, ours, 100);
        w.set_war(minor, B, true);
        w.set_active_player(minor);
        w.edit_city(city, |c| c.add_religion_pressure(theirs, 77));
        (guard, victim, city, ours, theirs)
    });
    let previous = sim.state().cities().get(city).unwrap().pressure_q8(ours);
    replay(
        &mut sim,
        Command::Combat(CombatOrder::Occupy(guard, Occupation::Condemn)),
    );
    assert!(sim.state().units().get(victim).is_none());
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.pressure_q8(theirs), 77 * 256);
    assert_eq!(c.pressure_q8(ours), (previous - 125 * 256).max(0));
}

#[test]
fn winning_pressure_finishes_after_a_loss_converts_qin_and_only_an_advance_grants_pilgrim() {
    let r = stock_rules();
    for guarded in [false, true] {
        let (mut sim, (a, city, ours, theirs)) = position(|w, _, city, ours, theirs| {
            w.edit_city(city, |c| {
                c.faiths.clear();
                c.add_religion_pressure(theirs, 250);
                c.add_religion_pressure(ours, 200);
                assert_eq!(c.majority_religion(), Some(theirs));
            });
            let a = religious(w, A, UnitKind::Apostle, SITE, ours, 100);
            w.edit_unit(a, |u| {
                u.promotions.insert(promotion("pilgrim").index());
                u.charges = 1;
            });
            w.edit_unit_grants(a, |g| g.deferred_charges = 3);
            let landmark = r
                .natural_wonders
                .iter()
                .position(|x| x.name == "Ik-Kil")
                .unwrap();
            w.set_natural_wonder(
                PlotId::new(495),
                c6_core::NaturalWonderKind::new(landmark as u16),
            );
            religious(w, B, UnitKind::Missionary, WEST, theirs, 1);
            if guarded {
                spawn_at(w, B, UnitKind::Warrior, WEST);
            }
            (a, city, ours, theirs)
        });
        replay(&mut sim, strike(a, WEST));
        let s = sim.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!((c.pressure_q8(theirs), c.pressure_q8(ours)), (0, 450 * 256));
        let victory = s.victory().unwrap();
        assert_eq!((victory.winner, victory.kind), (A, VictoryKind::Religion));
        let u = s.units().get(a).unwrap();
        assert_eq!(
            (u.plot, u.charges, s.unit_grants(a).deferred_charges),
            if guarded { (SITE, 1, 3) } else { (WEST, 4, 0) }
        );
    }
}
