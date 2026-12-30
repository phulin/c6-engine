//! Directed activation cases on the stock Duel roster.
use super::*;
use crate::{Command, ProgressionOrder, economy, lifecycle};
use c6_core::{CityId, GovernmentKind};
use c6_core::{
    CivicKind, PolicyKind, ProjectKind, PromotionKind, ResourceKind, TechKind, UnitKind,
};

fn settle_qin(w: &mut WorldMut<'_>) -> CityId {
    let r = stock_rules();
    let settler = *w
        .state()
        .players()
        .get(QIN)
        .unwrap()
        .units
        .iter()
        .find(|&&id| w.state().units().get(id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    let plot = lifecycle::can_found_city(r, w.state(), QIN, settler).unwrap();
    lifecycle::apply_found_city(w, QIN, settler, plot, String::new());
    w.state().players().get(QIN).unwrap().capital
}

fn activate_qin(state: GameState) -> (Simulator, Vec<crate::Observation>) {
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let events = sim.trace_decision(ROME, Command::EndTurn).unwrap();
    (sim, events)
}

#[test]
fn castles_improves_worked_great_wall_before_the_same_openings_culture() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = settle_qin(&mut w);
    let center = w.state().cities().get(city).unwrap().plot;
    let ring = w.state().board().geometry().neighbors_raw(center);
    let wall = r
        .available_improvements()
        .find(|d| d.key == "great_wall")
        .unwrap()
        .kind;
    for plot in [ring[0], ring[1]] {
        assert_eq!(w.state().board().owner(plot), Some(QIN));
        w.set_improvement(plot, wall);
    }
    w.edit_city(city, |c| c.worked_plots = vec![ring[0]]);
    let p = w.player_mut(QIN).unwrap();
    p.techs.insert(TechKind::Masonry.index());
    p.techs.insert(TechKind::Construction.index());
    p.set_current_tech(Some(TechKind::Castles));
    p.set_science_overflow(100_000);
    p.set_current_civic(Some(CivicKind::CodeOfLaws));
    p.set_culture_overflow(0);
    let rate = |s: &GameState| economy::treasury::research_yields(r, s, QIN).culture;
    let before = rate(w.state());
    let mut expected = w.state().clone();
    expected
        .world_mut(&mut crate::SimRuntime::setup())
        .player_mut(QIN)
        .unwrap()
        .techs
        .insert(TechKind::Castles.index());
    let after = rate(&expected);
    assert!(after > before);
    let (sim, _) = activate_qin(s);
    let p = sim.state().players().get(QIN).unwrap();
    assert!(p.has_tech(TechKind::Castles));
    assert_eq!(p.civic_progress[CivicKind::CodeOfLaws.index()], after);
}

#[test]
fn construction_finishes_games_before_opening_income_is_banked() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    settle_qin(&mut w);
    let civic = CivicKind::GamesAndRecreation;
    let dedication = c6_rules::Dedication::PenBrushAndVoice;
    w.set_world_era(Era::Classical);
    w.edit_age(QIN, |a| {
        a.dedications.insert(dedication as usize);
    });
    let before = w.state().players().get(QIN).unwrap().ages.era_score;
    let p = w.player_mut(QIN).unwrap();
    p.set_current_tech(Some(TechKind::Construction));
    p.set_science_overflow(100_000);
    p.set_current_civic(Some(civic));
    p.civic_progress[civic.index()] = 6800;
    p.set_culture_overflow(101);
    let rate = economy::treasury::research_yields(r, w.state(), QIN).culture;
    let (sim, events) = activate_qin(s);
    let p = sim.state().players().get(QIN).unwrap();
    assert_eq!(p.culture_overflow, 101 + rate);
    assert!(p.current_civic.is_none() && p.policy_unlocked_this_turn);
    assert!(events.windows(5).any(|pair| pair
        == [
            crate::Observation::EraScoreAwarded {
                player: QIN,
                points: 2,
                total: before + 2,
                dedication: None
            },
            crate::Observation::EraScoreAwarded {
                player: QIN,
                points: 1,
                total: before + 3,
                dedication: Some(dedication)
            },
            crate::Observation::EraScoreAwarded {
                player: QIN,
                points: 2,
                total: before + 5,
                dedication: None
            },
            crate::Observation::CivicCompleted { player: QIN, civic },
            crate::Observation::TechCompleted {
                player: QIN,
                tech: TechKind::Construction
            },
        ]));
}

#[test]
fn theology_retires_god_king_after_tax_before_faith_and_keeps_swap_history() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    settle_qin(&mut w);
    let theology = r.policy(PolicyKind::GodKing).obsolete_civic.unwrap();
    let p = w.player_mut(QIN).unwrap();
    p.civics.insert(CivicKind::CodeOfLaws.index());
    p.set_current_civic(Some(theology));
    p.set_culture_overflow(100_000);
    p.last_policy_change = Some(1);
    *p.active_policies_mut() = vec![PolicyKind::Discipline, PolicyKind::GodKing];
    let (gold, faith, envoys) = (p.gold, p.faith, p.envoys_available);
    let opening = economy::treasury::budget(r, w.state(), QIN, |_, _| {});
    let (sim, _) = activate_qin(s);
    let p = sim.state().players().get(QIN).unwrap();
    assert_eq!(p.gold, gold + opening.gold.net());
    assert_eq!(p.active_policies, [PolicyKind::Discipline]);
    let after = economy::treasury::budget(r, sim.state(), QIN, |_, _| {});
    assert!(after.total.faith < opening.total.faith);
    assert_eq!(p.faith, faith + after.total.faith * 100 / 256);
    assert_eq!(p.envoys_available, envoys + 1);
    assert_eq!(p.last_policy_change, Some(1));
    assert!(p.policy_unlocked_this_turn);
}

#[test]
fn envoy_awards_follow_the_civic_modifier_rows_through_future() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for actor in [ROME, QIN] {
        for (name, count) in [
            ("military_tradition", 0),
            ("military_training", 1),
            ("opera_ballet", 2),
            ("scorched_earth", 2),
            ("capitalism", 0),
            ("conservation", 3),
            ("nuclear_program", 0),
            ("cultural_heritage", 3),
            ("near_future_governance", 3),
            ("global_warming_mitigation", 3),
        ] {
            let c = r.civics.iter().find(|c| c.key == name).unwrap();
            let before = w.state().players().get(actor).unwrap().envoys_available;
            grant_civic(&mut w, actor, c.kind);
            grant_civic(&mut w, actor, c.kind);
            assert_eq!(
                w.state().players().get(actor).unwrap().envoys_available,
                before + count,
                "{name}"
            );
        }
    }
}

#[test]
fn a_free_civic_does_not_reset_a_paid_swap_or_its_decay_clock() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(30);
    let p = w.player_mut(ROME).unwrap();
    p.civics.insert(CivicKind::CodeOfLaws.index());
    p.policy_unlocked_this_turn = false;
    *p.active_policies_mut() = vec![PolicyKind::Discipline, PolicyKind::UrbanPlanning];
    p.last_policy_change = Some(28);
    p.set_gold(0);
    let cards = [PolicyKind::Discipline, PolicyKind::GodKing];
    assert!(validate_policies(r, w.state(), ROME, &cards).is_err());
    let cost = policy_unlock_cost(r, w.state(), ROME);
    w.player_mut(ROME).unwrap().set_gold(cost);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(
        ROME,
        Command::Progression(ProgressionOrder::SetPolicies {
            policies: cards.to_vec(),
        }),
    )
    .unwrap();
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    grant_civic(&mut w, ROME, CivicKind::ForeignTrade);
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!(p.gold, 0);
    assert_eq!(p.last_policy_change, Some(30));
    assert!(
        validate_policies(
            r,
            w.state(),
            ROME,
            &[PolicyKind::Discipline, PolicyKind::UrbanPlanning]
        )
        .is_err()
    );
    w.player_mut(ROME).unwrap().policy_unlocked_this_turn = false;
    w.set_turn(31);
    assert!(policy_unlock_cost(r, w.state(), ROME) > cost);
}

#[test]
fn returning_twice_to_oligarchy_restores_no_duplicate_legacy() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut p = w.player_mut(ROME).unwrap();
    p.civics.insert(CivicKind::PoliticalPhilosophy.index());
    p.set_government(GovernmentKind::Oligarchy);
    government::unlock_legacy(r, &mut p, 1);
    for turn in [20, 30] {
        w.set_turn(turn);
        w.player_mut(ROME).unwrap().policy_unlocked_this_turn = true;
        can_adopt_government(r, w.state(), ROME, GovernmentKind::Autocracy).unwrap();
        government::adopt(&mut w, ROME, GovernmentKind::Autocracy);
        if turn == 30 {
            w.set_turn(turn + 3);
            assert!(government::restore(&mut w, ROME));
        }
        w.set_turn(turn + 4);
        let p = w.player_mut(ROME).unwrap();
        assert!(policy_available(
            &p,
            Era::Ancient,
            r.policy(PolicyKind::OligarchicLegacy)
        ));
        p.active_policies_mut().push(PolicyKind::OligarchicLegacy);
        can_adopt_government(r, w.state(), ROME, GovernmentKind::Oligarchy).unwrap();
        government::adopt(&mut w, ROME, GovernmentKind::Oligarchy);
        let p = w.state().players().get(ROME).unwrap();
        assert_eq!(p.government, GovernmentKind::NONE);
        assert_eq!(p.anarchy.as_ref().unwrap().ends, turn + 7);
        w.set_turn(turn + 7);
        assert!(government::restore(&mut w, ROME));
        let p = w.state().players().get(ROME).unwrap();
        assert!(p.active_policies.is_empty());
        assert!(!policy_available(
            p,
            Era::Ancient,
            r.policy(PolicyKind::OligarchicLegacy)
        ));
    }
}

#[test]
fn losing_big_ben_clears_only_economic_slots_and_does_not_unlock_government() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(45);
    let city = settle_qin(&mut w);
    let site = w.state().cities().get(city).unwrap().territory[1];
    let wonder = r.wonders.iter().find(|d| d.key == "big_ben").unwrap().kind;
    w.complete_wonder(wonder, city, site);
    let p = w.player_mut(QIN).unwrap();
    p.civics.insert(CivicKind::CodeOfLaws.index());
    p.civics.insert(CivicKind::PoliticalPhilosophy.index());
    p.policy_unlocked_this_turn = false;
    p.last_policy_change = Some(44);
    *p.active_policies_mut() = vec![
        PolicyKind::Discipline,
        PolicyKind::UrbanPlanning,
        PolicyKind::GodKing,
    ];
    let layout = government::Layout::before(r, w.state(), QIN);
    w.transfer_city(city, ROME);
    layout.rebuild(&mut w);
    let p = w.state().players().get(QIN).unwrap();
    assert_eq!(p.active_policies, [PolicyKind::Discipline]);
    assert!(p.last_policy_change.is_none());
    assert_eq!(policy_unlock_cost(r, w.state(), QIN), 0);
    assert!(can_adopt_government(r, w.state(), QIN, GovernmentKind::Autocracy).is_err());
}

#[test]
fn leaving_a_dark_age_keeps_monasticism_through_culture_only() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    settle_qin(&mut w);
    w.set_turn(70);
    w.set_world_era(Era::Medieval);
    let card = r
        .policies
        .iter()
        .find(|p| p.key == "monasticism")
        .unwrap()
        .kind;
    let p = w.player_mut(QIN).unwrap();
    p.set_government(GovernmentKind::Autocracy);
    p.set_current_civic(Some(CivicKind::ForeignTrade));
    p.policy_unlocked_this_turn = false;
    p.last_policy_change = Some(60);
    p.set_culture_overflow(0);
    p.active_policies_mut().push(card);
    let rate = economy::treasury::research_yields(r, w.state(), QIN).culture;
    let (sim, _) = activate_qin(s);
    let p = sim.state().players().get(QIN).unwrap();
    assert_eq!(p.civic_progress[CivicKind::ForeignTrade.index()], rate);
    assert!(!p.has_policy(card) && !p.policy_unlocked_this_turn);
    assert_eq!(p.last_policy_change, Some(60));
    assert!(economy::treasury::research_yields(r, sim.state(), QIN).culture > rate);
}

#[test]
fn newly_revealed_iron_is_collected_after_research_on_the_same_activation() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = settle_qin(&mut w);
    let center = w.state().cities().get(city).unwrap().plot;
    w.set_resource(center, ResourceKind::Iron);
    let p = w.player_mut(QIN).unwrap();
    p.set_current_tech(r.resource(ResourceKind::Iron).reveal_tech);
    p.set_science_overflow(100_000);
    let p = w.state().players().get(QIN).unwrap();
    assert_eq!(
        economy::stockpile::accumulation(r, w.state(), p)[ResourceKind::Iron.index()],
        0
    );
    let mut sim = Simulator::from_snapshot(s);
    let events = sim.execute(ROME, Command::EndTurn).unwrap();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, crate::Notice::ResourceDiscovered { player: QIN, .. }))
    );
    let p = sim.state().players().get(QIN).unwrap();
    // The completed center contributes one discovery copy before collection.
    let rate = r.resource(ResourceKind::Iron).extraction;
    assert_eq!(p.strategic_amount(ResourceKind::Iron), 1 + rate);
    assert_eq!(
        economy::stockpile::accumulation(r, sim.state(), p)[ResourceKind::Iron.index()],
        rate
    );
}

#[test]
fn last_qin_charge_finishes_pyramids_and_both_builders_get_the_live_bonus() {
    use crate::state::{ProductionItem, ProductionOrder, WonderSite};
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = settle_qin(&mut w);
    let c = w.state().cities().get(city).unwrap();
    let b = w.state().board();
    let plot = *c
        .territory
        .iter()
        .find(|&&at| at != c.plot && b.is_passable_land(at) && !b.has_structure(at))
        .unwrap();
    w.set_terrain(plot, c6_rules::Terrain::Desert, false);
    w.set_feature(plot, c6_rules::Feature::None);
    let kind = c6_core::WonderKind::Pyramids;
    let item = ProductionItem::Wonder { kind, plot };
    let cost = r.wonder(kind).cost * 100;
    w.place_wonder_site(WonderSite {
        city,
        kind,
        plot,
        connections: [None; 2],
    });
    w.edit_city(city, |c| {
        c.queue = vec![ProductionOrder {
            item,
            cost,
            progress: cost - 3300,
            fraction: 0,
        }]
    });
    let unit = crate::world::spawn_unit(&mut w, QIN, UnitKind::Builder, plot, None);
    w.edit_unit(unit, |u| u.charges = 1);
    w.set_active_player(QIN);
    w.player_mut(QIN)
        .unwrap()
        .techs
        .insert(TechKind::Masonry.index());
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let report = sim
        .trace_decision(
            QIN,
            Command::Unit(crate::UnitOrder::WonderProduction { unit }),
        )
        .unwrap();
    assert!(report.contains(&crate::Observation::ProductionCompleted { city, item }));
    let old = sim.state().units().get(unit).unwrap();
    assert!(old.movement.is_zero());
    assert_eq!(old.charges, 1);
    let builders: Vec<_> = sim
        .state()
        .units()
        .iter()
        .filter(|(id, u)| *id != unit && u.owner == QIN && u.kind == UnitKind::Builder)
        .map(|(_, u)| u.charges)
        .collect();
    assert_eq!(builders, [5]);
    assert_eq!(
        sim.state().cities().get(city).unwrap().production_overflow,
        0
    );
}

#[test]
fn heroic_transition_retires_elite_forces_at_culture_and_keeps_earned_promotions() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    settle_qin(&mut w);
    w.set_world_era(Era::Industrial);
    w.edit_age(QIN, |a| a.age = Age::Dark);
    let p = w.state().players().get(QIN).unwrap();
    let unit = *p
        .units
        .iter()
        .find(|&&id| w.state().units().get(id).unwrap().kind == UnitKind::Warrior)
        .unwrap();
    let card = r.policies.iter().find(|d| d.key == "elite_forces").unwrap();
    assert!(government::eligible(r, w.state(), p, card));
    let golden = ages::thresholds(p).1;
    let xp = |s: &GameState| experience::multiplier_q8(r, s, s.units().get(unit).unwrap(), true);
    let base = xp(w.state());
    choices::grant(&mut w, unit, PromotionKind::Battlecry);
    w.player_mut(QIN)
        .unwrap()
        .active_policies_mut()
        .push(card.kind);
    w.edit_age(QIN, |a| a.era_score = golden);
    ages::advance(&mut w, Era::Modern);
    let p = w.state().players().get(QIN).unwrap();
    assert_eq!(p.ages.age, Age::Heroic);
    assert!(!government::eligible(r, w.state(), p, card));
    assert_eq!(xp(w.state()), base + 256);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let dedication = c6_rules::Dedication::ALL
        .into_iter()
        .find(|d| d.offered(Era::Modern))
        .unwrap();
    sim.execute(
        ROME,
        Command::Progression(ProgressionOrder::ChooseDedication { dedication }),
    )
    .unwrap();
    sim.trace_decision(ROME, Command::EndTurn).unwrap();
    let s = sim.state();
    assert!(!s.players().get(QIN).unwrap().has_policy(card.kind));
    assert_eq!(xp(s), base);
    assert!(
        s.units()
            .get(unit)
            .unwrap()
            .promotions
            .contains(PromotionKind::Battlecry.index())
    );
}

#[test]
fn space_policy_loses_only_its_last_operating_site_and_restores_after_repair() {
    use crate::progression::government;
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = settle_qin(&mut w);
    let [port, academy] = ["seaport", "military_academy"]
        .map(|key| r.available_buildings().find(|b| b.key == key).unwrap().kind);
    let card = r
        .policies
        .iter()
        .find(|d| d.key == "integrated_space_cell")
        .unwrap()
        .kind;
    w.player_mut(QIN).unwrap().active_policies_mut().push(card);
    let rate = |s: &GameState| {
        let c = s.cities().get(city).unwrap();
        let item = crate::state::ProductionItem::Project(ProjectKind::TerrestrialLaser);
        // A flat 600 Production cost and a base rate of 256 ticks.
        economy::production_turns_q8(r, s, c, item, 256, 0).unwrap()
    };
    w.add_city_building(city, port);
    w.add_city_building(city, academy);
    assert_eq!(rate(w.state()), 523);
    government::pillage_building(&mut w, city, port);
    assert_eq!(rate(w.state()), 523);
    government::remove_building(&mut w, city, academy);
    assert_eq!(rate(w.state()), 603);
    government::pillage_building(&mut w, city, port);
    assert_eq!(
        w.state().cities().get(city).unwrap().project_rounding.space,
        -1
    );
    w.add_city_building(city, port);
    assert_eq!(rate(w.state()), 525);
    government::pillage_building(&mut w, city, port);
    government::retract_policy_modifiers(&mut w, QIN, card);
    assert_eq!(
        w.state().cities().get(city).unwrap().project_rounding.space,
        -2
    );
}

#[test]
fn retiring_all_project_and_space_effects_changes_live_rocket_credit_after_reload() {
    use crate::progression::government;
    use crate::state::{ProductionItem, ProductionOrder};
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = settle_qin(&mut w);
    let c = w.state().cities().get(city).unwrap();
    let plot = *c.territory.iter().find(|&&p| p != c.plot).unwrap();
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Spaceport,
            plot,
        },
    );
    w.add_city_building(
        city,
        r.available_buildings()
            .find(|b| b.key == "seaport")
            .unwrap()
            .kind,
    );
    let card = r
        .policies
        .iter()
        .find(|d| d.key == "integrated_space_cell")
        .unwrap();
    let p = w.player_mut(QIN).unwrap();
    p.techs.insert(TechKind::Rocketry.index());
    p.set_government(
        r.governments
            .iter()
            .find(|g| g.key == "synthetic_technocracy")
            .unwrap()
            .kind,
    );
    p.active_policies_mut().push(card.kind);
    government::adopt(&mut w, QIN, GovernmentKind::Chiefdom);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!((c.project_rounding.all, c.project_rounding.space), (-1, -1));
    let mut state: GameState =
        serde_json::from_value(serde_json::to_value(w.state()).unwrap()).unwrap();
    let mut w = state.world_mut(&mut context);
    let item = ProductionItem::Project(ProjectKind::EarthSatellite);
    economy::can_produce(r, w.state(), city, item).unwrap();
    let cost = economy::city_production_cost_hundredths(
        r,
        w.state(),
        w.state().cities().get(city).unwrap(),
        item,
    );
    economy::queue::place_order(
        &mut w,
        city,
        ProductionOrder {
            item,
            cost,
            progress: 0,
            fraction: 0,
        },
        false,
    );
    assert_eq!(economy::credit_production(&mut w, city, 25600), None);
    assert_eq!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .active_order()
            .unwrap()
            .progress,
        25400
    );
}

// Standard 42, 143256. Rome changes from Autocracy to Classical Republic.
// The second economic slot is vacant before the AI inserts God King.
#[test]
fn policy_edits_after_government_change_use_physical_slot_numbers() {
    let r = stock_rules();
    let league = r
        .policies
        .iter()
        .find(|p| p.key == "diplomatic_league")
        .unwrap()
        .kind;
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let p = w.player_mut(ROME).unwrap();
    p.civics.insert(CivicKind::CodeOfLaws.index());
    p.civics.insert(CivicKind::EarlyEmpire.index());
    p.civics.insert(CivicKind::PoliticalPhilosophy.index());
    p.set_government(GovernmentKind::Autocracy);
    *p.active_policies_mut() = vec![
        PolicyKind::Discipline,
        PolicyKind::UrbanPlanning,
        league,
        PolicyKind::Colonization,
    ];
    government::adopt(&mut w, ROME, GovernmentKind::ClassicalRepublic);
    let p = w.state().players().get(ROME).unwrap();
    let slots = government::policy_positions(r, w.state(), p);
    assert_eq!(
        p.active_policies,
        [PolicyKind::UrbanPlanning, league, PolicyKind::Colonization]
    );
    assert_eq!(p.policy_positions(), [slots[0], slots[2], slots[3]]);
    let add = [(1, PolicyKind::GodKing), (3, PolicyKind::Discipline)].map(|(n, policy)| {
        crate::state::PolicyPlacement {
            position: slots[n],
            policy,
        }
    });
    let plan = government::prepare(r, w.state(), p, government::Loadout::Edit(&[], &add))
        .unwrap()
        .unwrap();
    plan.apply(&mut w, ROME);
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!(
        p.active_policies,
        [
            PolicyKind::UrbanPlanning,
            PolicyKind::GodKing,
            league,
            PolicyKind::Discipline
        ]
    );
    assert_eq!(p.policy_positions(), slots);
}
