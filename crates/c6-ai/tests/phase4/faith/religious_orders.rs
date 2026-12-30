//! Directed later positions on the seeded Rome–Qin map. Keep the two
//! default minors, active player and synchronized random streams intact.
use super::*;
use c6_core::{BeliefId, BuildingKind, UnitKind};
use c6_sim::combat::CombatTarget;

const SITE: PlotId = PlotId::new(497);
const EAST: PlotId = PlotId::new(498);
const WEST: PlotId = PlotId::new(496);

fn position<T>(
    setup: impl FnOnce(&mut WorldMut<'_>, CityId, CityId, ReligionId, ReligionId) -> T,
) -> (Simulator, T) {
    let (sim, rome, ostia, china) = start();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut establish = |founder, holy_city, founder_belief, follower_belief| {
        w.insert_religion(c6_sim::state::Religion {
            id: ReligionId::NONE,
            founder,
            holy_city,
            founder_belief,
            follower_belief,
            enhancer: None,
            worship: None,
        })
    };
    let ours = establish(A, rome, BeliefId::Tithe, BeliefId::WorkEthic);
    let theirs = establish(B, china, belief("pilgrimage"), belief("reliquaries"));
    w.edit_city(ostia, |c| c.found_religion(ours));
    w.edit_player_facts(A, |facts| facts.pantheon = Some(BeliefId::GodOfCraftsmen));
    w.edit_player_facts(B, |facts| facts.pantheon = Some(belief("divine_spark")));
    let result = setup(&mut w, ostia, china, ours, theirs);
    c6_sim::visibility::refresh_all(&mut w);
    (Simulator::from_snapshot(s), result)
}

fn religious(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: UnitKind,
    plot: PlotId,
    faith: ReligionId,
    hp: i16,
) -> UnitId {
    let id = spawn_at(w, owner, kind, plot);
    w.edit_unit(id, |u| {
        u.religion = Some(faith);
        u.hp = hp;
    });
    id
}

fn replay(sim: &mut Simulator, command: Command) {
    let mut restored = reload(sim);
    issue(sim, command.clone());
    issue(&mut restored, command);
    assert_eq!(restored.state(), sim.state());
}

fn strike(attacker: UnitId, plot: PlotId) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker,
        mode: AttackMode::Theological,
        plot,
    })
}

fn promotion(key: &str) -> c6_core::PromotionKind {
    stock_rules()
        .promotions
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind
}

#[test]
fn orders_finish_moves_but_only_movement_prevents_site_recovery() {
    let r = stock_rules();
    let guru_kind = r.units.iter().find(|d| d.religious_heal > 0).unwrap().kind;
    let purge = r
        .units
        .iter()
        .find(|d| d.flags.requires_inquisition)
        .unwrap()
        .kind;
    let (mut sim, (guru, foreign, civilian, missionary, inq, apostle, _)) =
        position(|w, city, _, ours, theirs| {
            w.edit_city(city, |c| c.add_religion_pressure(theirs, 100));
            let guru = religious(w, A, guru_kind, SITE, ours, 20);
            let foreign = religious(w, B, UnitKind::Missionary, WEST, ours, 95);
            let civilian = spawn_at(w, B, UnitKind::Builder, WEST);
            w.edit_unit(civilian, |u| u.hp = 10);
            let missionary = religious(w, A, UnitKind::Missionary, EAST, ours, 10);
            w.edit_unit(missionary, |u| {
                u.acted_this_turn = true;
                u.eligible_to_heal = false;
                u.has_moved = true;
            });
            let inq = religious(w, A, purge, PlotId::new(697), ours, 10);
            let apostle = religious(w, A, UnitKind::Apostle, PlotId::new(741), theirs, 10);
            let card = r
                .policies
                .iter()
                .find(|d| d.key == "inquisition")
                .unwrap()
                .kind;
            w.edit_player(A, |player| player.active_policies_mut().push(card));
            (guru, foreign, civilian, missionary, inq, apostle, ours)
        });
    let heal =
        c6_sim::progression::religion::religious_healing(sim.world(), A, guru).collect::<Vec<_>>();
    assert_eq!(heal.len(), 3);
    for pair in [(foreign, 5), (guru, 40), (missionary, 40)] {
        assert!(heal.contains(&pair));
    }
    assert_eq!(
        c6_sim::progression::religion::inquisition_cost(sim.rules(), sim.state(), A, apostle,).ok(),
        Some(1)
    );
    replay(
        &mut sim,
        Command::Religion(ReligionOrder::ReligiousHeal { unit: guru }),
    );
    replay(
        &mut sim,
        Command::Religion(ReligionOrder::LaunchInquisition { apostle }),
    );
    assert!(
        c6_sim::progression::religion::forecast_spread(sim.rules(), sim.state(), A, inq)
            .unwrap()
            .remove_heresy
    );
    replay(
        &mut sim,
        Command::Religion(ReligionOrder::RemoveHeresy { inquisitor: inq }),
    );
    replay(&mut sim, spread(missionary));
    for id in [guru, missionary, inq, apostle] {
        let u = sim.state().units().get(id).unwrap();
        assert!(u.movement.is_zero());
        assert_eq!(u.charges, 2);
        assert_eq!(u.acted_this_turn, id == missionary);
    }
    assert_eq!(sim.state().units().get(foreign).unwrap().hp, 100);
    assert_eq!(sim.state().units().get(civilian).unwrap().hp, 10);
    next(&mut sim, B);
    for (id, hp) in [(guru, 60), (inq, 10), (apostle, 10), (missionary, 50)] {
        assert_eq!(sim.state().units().get(id).unwrap().hp, hp);
    }
    next(&mut sim, A);
    for (id, hp) in [(guru, 60), (inq, 10), (apostle, 10)] {
        assert!(sim.state().units().get(id).unwrap().hp > hp);
    }
    assert_eq!(sim.state().units().get(missionary).unwrap().hp, 50);
}

#[test]
fn city_center_shelters_a_rival_at_peace_but_prevents_advance_at_war() {
    for war in [false, true] {
        let (mut sim, (attacker, defender, china)) = position(|w, _, china, ours, theirs| {
            w.set_war(A, B, war);
            let a = religious(w, A, UnitKind::Apostle, PlotId::new(495), ours, 100);
            let d = religious(w, B, UnitKind::Apostle, PlotId::new(494), theirs, 1);
            w.edit_unit(d, |u| {
                u.promotions.insert(promotion("martyr").index());
            });
            (a, d, china)
        });
        let target = PlotId::new(494);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.can_attack(attacker, AttackMode::Theological, target), war);
        let cmd = strike(attacker, target);
        if war {
            replay(&mut sim, cmd);
            assert!(sim.state().units().get(defender).is_none());
            assert_eq!(
                sim.state().units().get(attacker).unwrap().plot,
                PlotId::new(495)
            );
            let city = sim.state().cities().get(china).unwrap();
            assert_eq!(city.works.len(), 1);
            assert_eq!(city.works[0].creator, defender);
        } else {
            let before = sim.snapshot();
            assert!(sim.execute(A, cmd).is_err());
            assert_eq!(sim.state(), &before);
        }
    }
}

#[test]
fn rival_selection_skips_same_faith_then_prefers_strength_and_preserves_civilians() {
    for stack in [true, false] {
        let (mut sim, (a, d, builder, others)) = position(|w, _, _, ours, theirs| {
            let a = religious(w, A, UnitKind::Apostle, SITE, ours, 100);
            let builder = spawn_at(w, B, UnitKind::Builder, WEST);
            let mut others = vec![];
            if stack {
                others.push(religious(w, B, UnitKind::Apostle, WEST, ours, 100));
                others.push(religious(w, B, UnitKind::Missionary, WEST, theirs, 100));
            }
            let d = religious(w, B, UnitKind::Apostle, WEST, theirs, 1);
            (a, d, builder, others)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.iter_legal_attacks(a).collect::<Vec<_>>()[0].target,
            CombatTarget::Unit(d)
        );
        replay(&mut sim, strike(a, WEST));
        let units = sim.state().units();
        assert!(units.get(d).is_none());
        for id in others.into_iter().chain([builder]) {
            assert_eq!(units.get(id).unwrap().owner, B);
        }
        assert_eq!(units.get(a).unwrap().plot, if stack { SITE } else { WEST });
    }
}

#[test]
fn conversion_replaces_a_barbarian_escort_and_its_captive_without_a_rescue_prompt() {
    let (mut sim, (apostle, warrior, captive)) = position(|w, _, _, ours, _| {
        let barb = w
            .state()
            .players()
            .iter()
            .find(|(_, p)| p.kind == PlayerKind::Barbarian)
            .unwrap()
            .0;
        let apostle = religious(w, A, UnitKind::Apostle, SITE, ours, 30);
        w.edit_unit(apostle, |u| {
            u.promotions.insert(promotion("heathen_conversion").index());
        });
        let warrior = spawn_at(w, barb, UnitKind::Warrior, WEST);
        let captive = spawn_at(w, barb, UnitKind::Builder, WEST);
        w.record_capture(captive, B);
        w.record_barbarian_capture(captive, warrior);
        w.edit_unit(captive, |u| u.charges = 1);
        (apostle, warrior, captive)
    });
    let targets = c6_sim::progression::religion::conversion::targets(sim.world(), A, apostle);
    assert_eq!(targets.len(), 2);
    assert!(targets.contains(&warrior) && targets.contains(&captive));
    replay(
        &mut sim,
        Command::Religion(ReligionOrder::ConvertBarbarians { unit: apostle }),
    );
    let s = sim.state();
    for old in [warrior, captive] {
        assert!(s.units().get(old).is_none());
    }
    assert!(s.barbarian_captures().is_empty());
    let (builder, u) = s
        .units()
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Builder && u.plot == WEST && u.owner == A)
        .unwrap();
    assert_eq!(s.captured_from(builder), Some(B));
    assert_eq!(u.charges, 1);
    assert!(u.movement.is_zero());
    assert!(!s.units().get(apostle).unwrap().acted_this_turn);
    assert!(s.pending_capture().is_none());
}

#[test]
fn mont_st_michel_grant_and_proposal_share_history_and_never_refill_a_duplicate() {
    let r = stock_rules();
    let martyr = promotion("martyr");
    let orator = promotion("orator");
    let debater = promotion("debater");
    let (mut sim, city) = position(|w, city, _, _, _| {
        let wonder = r
            .wonders
            .iter()
            .find(|d| d.key == "mont_st_michel")
            .unwrap()
            .kind;
        w.complete_wonder(wonder, city, WEST);
        w.edit_player(A, |player| {
            for p in r
                .promotions
                .iter()
                .filter(|p| p.unit_class == c6_rules::UnitClass::Apostle)
            {
                if ![martyr, orator, debater].contains(&p.kind) {
                    player.promotion_history.push((p.kind, 2));
                }
            }
        });
        city
    });
    let before = sim.state().rng().gameplay.call_count();
    replay(
        &mut sim,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city,
            item: c6_sim::state::ProductionItem::Unit(UnitKind::Apostle),
        }),
    );
    let p = sim.state().players().get(A).unwrap();
    let id = *p.units.last().unwrap();
    let u = sim.state().units().get(id).unwrap();
    assert_eq!(sim.state().rng().gameplay.call_count() - before, 9);
    let proposal = u.promotion_choices.unwrap();
    assert_eq!(proposal[2], martyr);
    assert!(u.has_promotion(martyr));
    next(&mut sim, A);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.iter_legal_promotions(id).collect::<Vec<_>>(),
        vec![orator, debater]
    );
    let promote = |promotion| {
        Command::Unit(UnitOrder::PromoteUnit {
            unit: id,
            promotion,
        })
    };
    assert!(sim.validate(A, &promote(martyr)).is_err());
    replay(&mut sim, promote(orator));
    let u = sim.state().units().get(id).unwrap();
    assert_eq!(u.charges, 5);
    assert!(u.promotion_choices.is_none());
    assert_eq!(u.level, 1);
    next(&mut sim, A);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        c6_sim::progression::religion::inquisition_cost(sim.rules(), sim.state(), A, id,).ok(),
        Some(5)
    );
    assert!(v.iter_legal_promotions(id).next().is_none());
    replay(
        &mut sim,
        Command::Religion(ReligionOrder::LaunchInquisition { apostle: id }),
    );
    assert!(sim.state().units().get(id).is_none());
}

#[test]
fn theological_shore_crossing_needs_embarkation_and_applies_the_destination_domain() {
    let r = stock_rules();
    for (start_at_sea, end_at_sea, trained, allowed) in [
        (false, true, false, false),
        (false, true, true, true),
        (true, false, true, true),
        (true, true, true, false),
    ] {
        let (mut sim, a) = position(|w, _, _, ours, theirs| {
            let from = PlotId::new(495);
            if trained {
                w.edit_player_facts(A, |facts| {
                    facts.techs.insert(r.embark_tech.unwrap().index())
                });
            }
            if start_at_sea {
                w.set_terrain(from, Terrain::Coast, false);
            }
            if end_at_sea {
                w.set_terrain(WEST, Terrain::Coast, false);
            }
            let a = religious(w, A, UnitKind::Apostle, from, ours, 100);
            let d = religious(w, B, UnitKind::Missionary, WEST, theirs, 1);
            w.edit_unit(a, |u| u.embarked = start_at_sea);
            w.edit_unit(d, |u| u.embarked = end_at_sea);
            a
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.can_attack(a, AttackMode::Theological, WEST), allowed);
        if allowed {
            replay(&mut sim, strike(a, WEST));
            let u = sim.state().units().get(a).unwrap();
            assert_eq!((u.plot, u.embarked), (WEST, end_at_sea));
        } else {
            assert!(sim.validate(A, &strike(a, WEST)).is_err());
        }
    }
}

#[test]
fn the_great_wall_grants_fortification_but_no_military_terrain_bonus_in_theology() {
    let r = stock_rules();
    let (sim, a) = position(|w, _, _, ours, theirs| {
        let wall = r
            .improvements
            .iter()
            .find(|d| d.key == "great_wall")
            .unwrap();
        w.set_improvement(WEST, wall.kind);
        let a = religious(w, A, UnitKind::Apostle, SITE, ours, 100);
        let d = religious(w, B, UnitKind::Apostle, WEST, theirs, 100);
        w.edit_unit(d, |u| u.fortified_turns = wall.grant_fortification);
        a
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let f = v.iter_legal_attacks(a).collect::<Vec<_>>()[0].forecast;
    assert_eq!(f.defender_strength, 116);
}

#[test]
fn captured_rome_uses_the_first_faith_on_the_site_for_terrain_only() {
    let r = stock_rules();
    for first_is_rival in [false, true] {
        let (mut sim, (a, d, rome, ours, theirs)) = position(|w, _, _, ours, theirs| {
            let rome = w.state().religions().get(ours).unwrap().holy_city;
            w.transfer_city(rome, B);
            w.set_war(A, B, true);
            w.edit_religion(ours, |f| f.enhancer = Some(belief("monastic_isolation")));
            let site = PlotId::new(697);
            let a = religious(w, A, UnitKind::Apostle, PlotId::new(741), theirs, 100);
            if !first_is_rival {
                religious(w, B, UnitKind::Missionary, site, theirs, 100);
            }
            let d = religious(w, B, UnitKind::Apostle, site, ours, 1);
            (a, d, rome, ours, theirs)
        });
        let site = PlotId::new(697);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let action = v
            .iter_legal_attacks(a)
            .collect::<Vec<_>>()
            .into_iter()
            .find(|x| x.target_plot == site)
            .unwrap();
        assert_eq!(action.target, CombatTarget::Unit(d));
        let site_faith = (economy::district_adjacency_yields(
            r,
            sim.state(),
            c6_core::DistrictKind::HolySite,
            site,
        )
        .faith
            + r.building(BuildingKind::Shrine).yields.faith
            + r.building(BuildingKind::Temple).yields.faith)
            / 100;
        assert_eq!(
            action.forecast.defender_strength,
            100 + if first_is_rival { 15 + site_faith } else { 0 }
        );
        let c = sim.state().cities().get(rome).unwrap();
        let previous = c.pressure_q8(ours);
        let incoming = c.pressure_q8(theirs);
        replay(&mut sim, strike(a, site));
        let c = sim.state().cities().get(rome).unwrap();
        assert_eq!(c.owner, B);
        assert_eq!(c.pressure_q8(ours), previous);
        assert_eq!(c.pressure_q8(theirs), incoming + 250 * 256);
    }
}

#[path = "ordination.rs"]
mod ordination;

#[path = "theological_frontier.rs"]
mod theological_frontier;
