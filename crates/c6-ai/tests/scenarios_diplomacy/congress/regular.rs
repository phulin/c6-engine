use super::*;
use c6_ai::{HeuristicPolicy, Policy};
use c6_core::{
    BuildingKind, DistrictKind, GovernmentKind, PolicyKind, ProjectKind, ResourceKind, TechKind,
    UnitKind,
};
use c6_sim::state::{
    ProductionItem, ProductionOrder,
    congress::{Target, UnitCost, WorkObject},
};
use c6_sim::{CityOrder, MovementOrder, UnitOrder};

fn vote(target: Target, support: bool, votes: u16) -> Command {
    Command::Vote(Vote {
        choice: Resolution { target, support },
        votes,
    })
}

fn reopened(sim: &Simulator, issues: &[Issue]) -> Simulator {
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_congress_agenda(issues.to_vec());
    assert!(w.state().congress().ballots.is_empty());
    Simulator::from_snapshot(s)
}

fn enact(sim: &Simulator, choices: &[(Target, bool)]) -> Simulator {
    let issues: Vec<_> = choices.iter().map(|(t, _)| t.issue()).collect();
    let mut sim = reopened(sim, &issues);
    for actor in [A, B] {
        for &(t, support) in choices {
            assert_eq!(sim.state().active_player(), actor);
            sim.execute(actor, vote(t, support, 1)).unwrap();
        }
    }
    assert!(sim.state().congress().agenda.is_empty());
    sim
}

fn pair<T>(f: impl FnOnce(&mut WorldMut<'_>, CityId, CityId) -> T) -> (Simulator, T) {
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let away = found(w, B, 12);
        w.set_met(A, B);
        w.set_world_era(Era::Modern);
        f(w, home, away)
    })
}

#[test]
fn ordinary_play_precedes_the_scheduled_ballot_on_the_same_turn() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
        let unit = spawn(w, A, UnitKind::Warrior, 4);
        w.set_world_era(Era::Medieval);
        w.set_turn(29);
        w.set_congress_next_session(30);
        w.set_active_player(B);
        unit
    });
    sim.execute(B, Command::ForceEndTurn).unwrap();
    assert_eq!(sim.state().turn(), 30);
    assert!(sim.state().congress().agenda.is_empty());
    let fortify = Command::Movement(MovementOrder::FortifyUnit { unit });
    sim.execute(A, fortify.clone()).unwrap();
    sim.execute(A, Command::ForceEndTurn).unwrap();
    assert!(sim.state().congress().agenda.is_empty());
    // The scheduled segment must survive an ordinary-turn checkpoint.
    let mut sim = Simulator::from_snapshot(sim.snapshot());
    sim.execute(B, Command::ForceEndTurn).unwrap();
    assert_eq!(sim.state().turn(), 30);
    assert_eq!(sim.state().active_player(), A);
    assert!(!sim.state().congress().agenda.is_empty());
    assert!(sim.validate(A, &fortify).is_err());
}

#[test]
fn timer_era_draw_voter_privacy_and_resume_before_activation() {
    let (sim, unit) = scenario(
        &[PlayerKind::Major, PlayerKind::CityState, PlayerKind::Major],
        |w| {
            found(w, A, 2);
            found(w, B, 10);
            found(w, C, 18);
            let unit = spawn(w, A, UnitKind::Warrior, 4);
            w.set_world_era(Era::Modern);
            w.set_turn(29);
            advance(w);
            assert!(w.state().congress().agenda.is_empty());
            w.set_turn(30);
            advance(w);
            unit
        },
    );
    let c = sim.state().congress();
    assert_eq!(c.agenda.len(), 4);
    assert_eq!(
        c.agenda[3],
        Issue::Competition(c6_rules::CompetitionKind::WorldsFair)
    );
    assert_ne!(c.agenda[0], c.agenda[1]);
    assert_eq!(c.agenda[2], Issue::DiplomaticVictory);
    assert_eq!(c.next_session, 60);
    assert!(c.agenda.iter().all(|i| !matches!(
        i,
        Issue::WorldReligion
            | Issue::Luxury
            | Issue::PublicWorks
            | Issue::ArmsControl
            | Issue::DeforestationTreaty
    )));
    let mut sim = sim;
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .congress_targets(Issue::DiplomaticVictory),
        [Player(A)]
    );
    let before = sim.snapshot();
    for cmd in [
        Command::EndTurn,
        Command::Movement(MovementOrder::FortifyUnit { unit }),
        vote(Player(C), true, 1),
        vote(Player(B), true, 1),
    ] {
        assert!(sim.execute(A, cmd).is_err());
        assert_eq!(sim.state(), &before);
    }
    let mut policy = HeuristicPolicy::new();
    let mut rng = c6_core::Rng::from_seed(17);
    for (_i, id) in [A, A, A, A, C, C, C, C].into_iter().enumerate() {
        assert_eq!(sim.state().active_player(), id);
        let view = PlayerView::from_simulator(&sim, id).unwrap();
        assert!(
            view.iter_obligations()
                .all(|o| matches!(o, Obligation::Vote(_)))
        );
        let cmd = policy.choose_command(&view, &mut rng);
        assert!(matches!(cmd, Command::Vote(_)));
        let mut restored = Simulator::from_snapshot(
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
        );
        sim.execute(id, cmd.clone()).unwrap();
        restored.execute(id, cmd).unwrap();
        assert_eq!(sim.state(), restored.state());
    }
    assert_eq!(sim.state().active_player(), A);
    assert_eq!(sim.state().turn(), 31);
}

#[test]
fn ties_use_largest_bloc_then_first_voter_and_percentage_of_favor_spent() {
    let (sim, ()) = pair(|w, _, _| {
        w.set_diplomatic_favor(A, 100);
        w.set_diplomatic_favor(B, 20);
    });
    let mut s = reopened(&sim, &[Issue::TradeTreaty, Issue::MigrationTreaty]);
    s.execute(A, vote(Trade(A), true, 2)).unwrap();
    s.execute(A, vote(Migration(A), false, 1)).unwrap();
    s.execute(B, vote(Trade(B), true, 2)).unwrap();
    s.execute(B, vote(Migration(B), true, 1)).unwrap();
    let c = s.state().congress();
    assert_eq!(c.outcome(Trade(B)), Some(true));
    assert_eq!(c.outcome(Migration(A)), Some(false));
    assert_eq!(s.state().players().get(A).unwrap().diplomatic_favor, 95);
    assert_eq!(s.state().players().get(B).unwrap().diplomatic_favor, 10);
    let (mut s, ()) = scenario(&[PlayerKind::Major; 3], |w| {
        for (id, x) in [(A, 2), (B, 10), (C, 18)] {
            found(w, id, x);
            w.set_diplomatic_favor(id, 10);
        }
        w.add_congress_agenda_issue(Issue::TradeTreaty);
    });
    for id in [A, B] {
        s.execute(id, vote(Trade(id), true, 1)).unwrap();
    }
    s.execute(C, vote(Trade(C), false, 2)).unwrap();
    assert_eq!(s.state().congress().outcome(Trade(C)), Some(false));
}

#[test]
fn arms_treaty_changes_both_inventories_once_and_public_relations_is_symmetric() {
    let (sim, ()) = pair(|w, _, _| {
        w.set_weapon_counts(A, [3, 2]);
        w.set_weapon_counts(B, [0, 1]);
    });
    let s = enact(&sim, &[(Arms(A), true), (Grievances(B), true)]);
    assert_eq!(s.state().players().get(B).unwrap().arsenal.weapons, [3, 2]);
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.add_grievances(A, B, 15);
    w.add_grievances(B, A, 4);
    assert_eq!(
        w.state().diplomacy().get(A, B).grievances - w.state().diplomacy().get(B, A).grievances,
        22
    );
    let s = enact(&s, &[(Arms(B), false), (Grievances(A), false)]);
    assert_eq!(s.state().players().get(A).unwrap().arsenal.weapons, [3, 2]);
    assert_eq!(s.state().players().get(B).unwrap().arsenal.weapons, [0, 0]);
    let mut state = s.snapshot();
    state.world_mut(&mut context).add_grievances(B, A, 15);
    assert_eq!(state.diplomacy().get(B, A).grievances, 7);
}

#[test]
fn luxury_copies_wrap_to_the_same_city_and_bans_do_not_remove_the_resource() {
    let (sim, city) = pair(|w, home, _| {
        w.set_resource(plot(2), ResourceKind::Silk);
        w.add_free_luxury(A, ResourceKind::Silk, 1);
        home
    });
    let s = reopened(&sim, &[Issue::Luxury]);
    let offers = PlayerView::from_simulator(&s, A)
        .unwrap()
        .congress_targets(Issue::Luxury);
    assert_eq!(offers, [Luxury(ResourceKind::Silk)]);
    assert!(
        s.validate(A, &vote(Luxury(ResourceKind::Jeans), true, 1))
            .is_err()
    );
    let s = enact(&sim, &[(Luxury(ResourceKind::Silk), true)]);
    assert_eq!(s.state().cities().get(city).unwrap().luxury_amenities, 8);
    let s = enact(&s, &[(Luxury(ResourceKind::Silk), false)]);
    assert_eq!(s.state().cities().get(city).unwrap().luxury_amenities, 0);
    assert_eq!(
        s.state().board().resource(plot(2)),
        Some(ResourceKind::Silk)
    );
    let s = enact(&s, &[(Trade(A), true)]);
    assert_eq!(s.state().cities().get(city).unwrap().luxury_amenities, 1);
}

#[test]
fn luxury_resolutions_leave_city_state_amenities_alone() {
    let (sim, minor) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 13);
            let minor = found(w, C, 7);
            w.set_resource(plot(2), ResourceKind::Silk);
            w.set_resource(plot(7), ResourceKind::Silk);
            w.add_free_luxury(C, ResourceKind::Silk, 1);
            w.set_met(A, B);
            w.set_world_era(Era::Modern);
            minor
        },
    );
    for supported in [false, true] {
        let mut s = enact(&sim, &[(Luxury(ResourceKind::Silk), supported)]);
        economy::reconcile_luxury_amenities(&mut s.world_mut());
        assert_eq!(s.state().cities().get(minor).unwrap().luxury_amenities, 1);
    }
}

#[test]
fn unit_price_ballots_exclude_civilians_and_do_not_leak_across_currencies() {
    let (sim, city) = pair(|_, home, _| home);
    let price = |s: &Simulator, k| {
        let item = ProductionItem::Unit(k);
        (
            economy::production_cost_hundredths(s.state(), A, item),
            economy::gold_purchase_cost_hundredths(s.state(), city, item).unwrap(),
        )
    };
    let baseline = price(&sim, UnitKind::Warrior);
    let civilian = price(&sim, UnitKind::Builder);
    for (unit_cost, up, expected) in [
        (UnitCost::Production, true, (baseline.0 * 2, baseline.1)),
        (UnitCost::Production, false, (baseline.0 / 2, baseline.1)),
        (UnitCost::Gold, true, (baseline.0, baseline.1 * 2)),
        (UnitCost::Gold, false, (baseline.0, baseline.1 / 2)),
    ] {
        let s = enact(&sim, &[(Cost(unit_cost), up)]);
        assert_eq!(price(&s, UnitKind::Warrior), expected);
        assert_eq!(price(&s, UnitKind::Builder), civilian);
    }
}

#[test]
fn power_ban_interrupts_production_and_district_bonus_doubles_new_investment() {
    let (sim, city) = pair(|w, home, _| {
        w.append_city_order(
            home,
            ProductionOrder {
                item: ProductionItem::Building(BuildingKind::CoalPowerPlant),
                cost: 30000,
                progress: 100,
                fraction: 0,
            },
        );
        home
    });
    let s = enact(
        &sim,
        &[
            (PowerPlant(BuildingKind::CoalPowerPlant), true),
            (District(DistrictKind::CityCenter), false),
        ],
    );
    assert!(s.state().cities().get(city).unwrap().queue.is_empty());
    let monument = ProductionItem::Building(BuildingKind::Monument);
    assert!(economy::can_produce(s.state(), city, monument).is_err());
    let mut s = enact(&s, &[(District(DistrictKind::CityCenter), true)]);
    s.execute(
        A,
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            city,
            item: monument,
        }),
    )
    .unwrap();
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let first = w.state().cities().get(city).unwrap().queue[0].progress;
    let overflow = w.state().cities().get(city).unwrap().production_overflow;
    economy::credit_production(&mut w, city, 100);
    assert_eq!(
        w.state().cities().get(city).unwrap().queue[0].progress,
        first + 2 * (100 + overflow)
    );
}

#[test]
fn heritage_only_changes_tourism_and_ideology_reopens_policy_choices() {
    use c6_sim::state::works::{Slot, Venue, Work};
    let (sim, city) = pair(|w, home, _| {
        w.insert_work(Work {
            authorship: None,
            relic: None,
            artifact: None,
            kind: c6_rules::WorkKind::Writing,
            creator: UnitId::NONE,
            slot: Slot {
                city: home,
                venue: Venue::Building(BuildingKind::Palace),
                index: 0,
            },
            movable_on: 0,
        });
        w.set_government(A, GovernmentKind::Autocracy);
        w.add_active_policy(A, PolicyKind::Discipline);
        w.set_policy_unlocked_this_turn(A, false);
        w.grant_civic(A, c6_core::CivicKind::CodeOfLaws);
        home
    });
    let output = |s: &Simulator| {
        c6_sim::progression::works::owner_output(s.state(), s.state().cities().get(city).unwrap())
    };
    let (y, t) = output(&sim);
    assert!(t > 0);
    let s = enact(
        &sim,
        &[
            (Heritage(WorkObject::Writing), true),
            (Government(GovernmentKind::Autocracy), true),
        ],
    );
    assert_eq!(output(&s), (y, t * 2));
    let p = s.state().players().get(A).unwrap();
    assert_eq!(p.active_policies, [PolicyKind::Discipline]);
    assert!(p.policy_unlocked_this_turn);
    let s = enact(&s, &[(Heritage(WorkObject::Writing), false)]);
    assert_eq!(output(&s), (y, 0));
}

#[test]
fn deforestation_applies_to_auto_clearing_but_second_growth_cannot_earn_bonus_gold() {
    let (sim, (city, builder)) = pair(|w, city, _| {
        w.grant_tech(A, TechKind::Mining);
        w.grant_tech(A, TechKind::Writing);
        w.plant_forest(plot(3));
        (city, spawn(w, A, UnitKind::Builder, 3))
    });
    let choice = Feature(c6_rules::Feature::Woods);
    let item = ProductionItem::District {
        kind: DistrictKind::Campus,
        plot: plot(3),
    };
    let blocked = enact(&sim, &[(choice, true)]);
    assert!(economy::can_produce(blocked.state(), city, item).is_err());
    let mut encouraged = enact(&sim, &[(choice, false)]);
    economy::can_produce(encouraged.state(), city, item).unwrap();
    let action = c6_sim::BuilderAction::RemoveFeature;
    let plan =
        economy::actions::prepare_builder_action(encouraged.state(), A, builder, action).unwrap();
    assert_eq!(plan.yields, c6_core::Yields::ZERO);
    let gold = encouraged.state().players().get(A).unwrap().gold;
    encouraged
        .execute(
            A,
            Command::Unit(UnitOrder::BuilderAction { builder, action }),
        )
        .unwrap();
    assert_eq!(encouraged.state().players().get(A).unwrap().gold, gold);
}

#[test]
fn deforestation_uses_real_chop_amount_and_does_not_double_faith_credit() {
    use c6_sim::BuilderAction;
    let (sim, builder) = pair(|w, _, _| {
        w.grant_tech(A, TechKind::Mining);
        w.set_feature(plot(3), c6_rules::Feature::Woods);
        spawn(w, A, UnitKind::Builder, 3)
    });
    let command = Command::Unit(UnitOrder::BuilderAction {
        builder,
        action: BuilderAction::RemoveFeature,
    });
    let choice = Feature(c6_rules::Feature::Woods);
    let blocked = enact(&sim, &[(choice, true)]);
    assert!(blocked.validate(A, &command).is_err());
    let mut s = enact(&sim, &[(choice, false)]);
    let plan = economy::actions::prepare_builder_action(
        s.state(),
        A,
        builder,
        BuilderAction::RemoveFeature,
    )
    .unwrap();
    assert!(plan.yields.production > 0);
    assert_eq!(plan.yields.gold, plan.yields.production);
    let gold = s.state().players().get(A).unwrap().gold;
    s.execute(A, command).unwrap();
    assert_eq!(
        s.state().players().get(A).unwrap().gold,
        gold + i64::from(plan.yields.gold)
    );
}

#[test]
fn trade_treaty_rewards_the_destination_and_recall_is_bidirectional() {
    use crate::trade::{allowed, send, setup};
    use economy::trade::{city_trade_route_yields, trade_capacity};
    let (mut sim, (_, away, trader)) = scenario(&[PlayerKind::Major; 2], |w| setup(w, 10));
    send(&mut sim, trader, away);
    let capacity = trade_capacity(sim.state(), B);
    let income = city_trade_route_yields(sim.state(), away);
    let s = enact(&sim, &[(Trade(B), true)]);
    assert_eq!(trade_capacity(s.state(), B), capacity + 1);
    assert_eq!(
        city_trade_route_yields(s.state(), away).gold,
        income.gold + 400
    );
    for target in [A, B] {
        let s = enact(&sim, &[(Trade(target), false)]);
        assert_eq!(trade_capacity(s.state(), B), capacity);
        assert_eq!(s.state().trade_routes().iter().count(), 0);
        assert!(!allowed(&s, trader, away));
        let s = enact(&s, &[(Migration(A), true)]);
        assert!(allowed(&s, trader, away));
    }
}

#[test]
fn sovereignty_changes_flat_yields_or_suppresses_the_bonus_without_dislodging_the_suzerain() {
    use c6_rules::{CityState, CityStateCategory};
    let (sim, (home, minor)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let (home, _, _) = crate::trade::setup(w, 13);
            let minor = found(w, C, 7);
            w.set_met(A, C);
            w.set_city_state_identity(C, Some(CityState::Anshan));
            w.add_envoys(A, C, 3);
            (home, minor)
        },
    );
    let income = |s: &Simulator| economy::trade::route_yields(s.state(), home, minor);
    let target = CityStates(CityStateCategory::Scientific);
    let s = enact(&sim, &[(target, true), (Trade(A), false)]);
    assert_eq!(income(&s).science, income(&sim).science + 200);
    assert!(s.state().receives_suzerain_bonus(A, C));
    let s = enact(&s, &[(target, false)]);
    assert_eq!(income(&s), income(&sim));
    assert_eq!(s.state().suzerain(C), Some(A));
    assert!(!s.state().receives_suzerain_bonus(A, C));
}

#[test]
fn espionage_ban_and_two_level_bonus_use_the_matching_operation() {
    use crate::espionage::{advance, completion, operate, roll_seed, training};
    use c6_rules::Mission;
    use c6_sim::espionage::{Order, Outcome};
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let sim = advance(sim.snapshot(), 8);
    let mission = Mission::SabotageProduction;
    let banned = enact(&sim, &[(Operation(mission), false)]);
    assert!(banned.validate(A, &operate(mission)).is_err());
    assert!(banned.validate(A, &operate(Mission::GainSources)).is_ok());
    for (selected, expected) in [
        (mission, Outcome::Success),
        (Mission::GreatWorkHeist, Outcome::SuccessMustEscape),
    ] {
        let mut s = enact(&sim, &[(Operation(selected), true)]);
        s.execute(A, operate(mission)).unwrap();
        let mut state = s.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_gameplay_rng(roll_seed(135..160));
        let resolved = advance(state, completion(&s));
        assert_eq!(
            resolved
                .state()
                .players()
                .get(A)
                .unwrap()
                .espionage
                .missions()
                .last()
                .unwrap()
                .initial,
            expected
        );
    }
}

#[test]
fn migration_affects_both_food_and_loyalty_and_the_selected_empire_alone() {
    let (sim, (city, foreign)) = pair(|_, home, away| (home, away));
    let pressure =
        |s: &Simulator, id| c6_sim::diplomacy::loyalty::loyalty_per_turn_q8(s.state(), id);
    let a = enact(&sim, &[(Migration(A), true)]);
    let b = enact(&sim, &[(Migration(A), false)]);
    assert_eq!(pressure(&b, city) - pressure(&a, city), 10 * 256);
    assert_eq!(pressure(&a, foreign), pressure(&b, foreign));
    assert!(
        a.state().cities().get(city).unwrap().food_stored
            > b.state().cities().get(city).unwrap().food_stored
    );
    // Each sign of the treaty leaves one negative Q8 tick on expiry.
    for active in [&a, &b] {
        let next = enact(active, &[(Migration(B), true)]);
        let correction = |id| next.state().cities().get(id).unwrap().growth_rounding_q8;
        assert_eq!((correction(city), correction(foreign)), (-1, 0));
    }
}

#[test]
fn district_bomb_and_border_freeze_apply_only_for_the_resolution_lifetime() {
    let (sim, city) = pair(|w, home, _| {
        w.set_city_culture_stored(home, 100_000);
        home
    });
    let frozen = enact(&sim, &[(Borders(A), false)]);
    let home = frozen.state().cities().get(city).unwrap();
    assert_eq!(home.culture_stored, 100_000);
    let active = enact(&sim, &[(Borders(A), true)]);
    let mut state = active.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let previous = w.state().cities().get(city).unwrap().territory.len();
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Campus,
            plot: plot(3),
        },
    );
    assert!(w.state().cities().get(city).unwrap().territory.len() > previous);
}

#[test]
fn both_military_ballots_pass_but_only_a_attaches_a_combat_modifier() {
    let (sim, unit) = pair(|w, _, _| spawn(w, A, UnitKind::Warrior, 4));
    let target = Units(UnitClass::Melee);
    let strength = |s: &Simulator| {
        c6_sim::combat::evaluate_unit_strength(
            s.state(),
            unit,
            true,
            AttackMode::Melee,
            None,
            plot(4),
            plot(5),
        )
    };
    let base = strength(&sim);
    let a = enact(&sim, &[(target, true)]);
    assert_eq!(strength(&a), base + 5);
    let b = enact(&a, &[(target, false)]);
    assert_eq!(b.state().congress().outcome(target), Some(false));
    assert_eq!(strength(&b), base);
}

#[test]
fn public_works_investment_uses_the_selected_project_and_applies_to_overflow() {
    let (sim, city) = pair(|w, home, _| {
        economy::complete_item(
            w,
            home,
            ProductionItem::District {
                kind: DistrictKind::Spaceport,
                plot: plot(3),
            },
        );
        w.grant_tech(A, TechKind::Rocketry);
        home
    });
    let s = reopened(&sim, &[Issue::PublicWorks]);
    assert_eq!(
        PlayerView::from_simulator(&s, A)
            .unwrap()
            .congress_targets(Issue::PublicWorks)
            .len(),
        10
    );
    for (chosen, side, pct) in [
        (ProjectKind::MoonLanding, true, 100),
        (ProjectKind::EarthSatellite, true, 200),
        (ProjectKind::EarthSatellite, false, 50),
    ] {
        let mut s = enact(&sim, &[(Project(chosen), side)]);
        s.execute(
            A,
            Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item: ProductionItem::Project(ProjectKind::EarthSatellite),
            }),
        )
        .unwrap();
        let mut state = s.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let overflow = w.state().cities().get(city).unwrap().production_overflow;
        economy::credit_production(&mut w, city, 100);
        assert_eq!(
            w.state().cities().get(city).unwrap().queue[0].progress,
            (overflow + 100) * pct / 100
        );
    }
}

#[test]
fn disabled_diplomatic_victory_skips_injection_while_regular_congress_continues() {
    let (sim, ()) = pair(|w, _, _| {
        w.set_victory_options(c6_sim::state::VictoryOptions {
            diplomacy: false,
            ..Default::default()
        });
        w.set_turn(30);
        advance(w);
    });
    let s = sim.state();
    let agenda = &s.congress().agenda;
    assert!(!agenda.contains(&Issue::DiplomaticVictory));
    assert!(agenda.len() >= 2 && agenda[0] != agenda[1]);
    assert!(s.congress().pending(A).next().is_some());
    assert!(s.congress().pending(B).next().is_some());
}

#[test]
fn target_tie_accumulates_spend_in_seat_order_and_b_uses_only_a_supporters() {
    let (mut s, ()) = scenario(&[PlayerKind::Major; 3], |w| {
        for (id, x, amount) in [(A, 2, 10), (B, 10, 10), (C, 18, 80)] {
            found(w, id, x);
            w.set_diplomatic_favor(id, amount);
        }
        w.set_met(A, B);
        w.set_congress_agenda(vec![Issue::TradeTreaty, Issue::BorderControl]);
    });
    for id in [A, B, C] {
        s.execute(
            id,
            vote(
                Trade(if id == C { C } else { A }),
                true,
                if id == C { 4 } else { 2 },
            ),
        )
        .unwrap();
        s.execute(id, vote(Borders(id), false, 1)).unwrap();
    }
    // Four votes each. A's bloc spent 20 over a denominator of 10 + 20,
    // while C spent 60 of 80. The three free B ballots tie by index.
    assert_eq!(s.state().congress().outcome(Trade(C)), Some(true));
    assert_eq!(s.state().congress().outcome(Borders(A)), Some(false));
    assert_eq!(
        [A, B, C].map(|id| s.state().players().get(id).unwrap().diplomatic_favor),
        [5, 5, 20]
    );
}

#[test]
fn city_state_retains_chopping_and_its_existing_production_quote() {
    use c6_sim::BuilderAction;
    let item = ProductionItem::Unit(UnitKind::Warrior);
    let (sim, cities) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            [(B, 10), (C, 18)].map(|(id, x)| {
                let city = found(w, id, x);
                w.grant_tech(id, TechKind::Mining);
                w.set_feature(plot(x + 1), c6_rules::Feature::Woods);
                let cost = economy::production_cost_hundredths(w.state(), id, item);
                w.append_city_order(
                    city,
                    ProductionOrder {
                        item,
                        cost,
                        progress: 100,
                        fraction: 0,
                    },
                );
                (city, cost)
            })
        },
    );
    let sim = enact(
        &sim,
        &[
            (Cost(UnitCost::Production), true),
            (Feature(c6_rules::Feature::Woods), true),
        ],
    );
    for ((city, price), (id, x, major)) in cities.into_iter().zip([(B, 11, true), (C, 19, false)]) {
        let quote = sim.state().cities().get(city).unwrap().queue[0];
        assert_eq!(quote.cost, if major { 2 * price } else { price });
        assert_eq!(quote.progress, 100);
        let chop =
            economy::actions::harvest_at(sim.state(), id, plot(x), BuilderAction::RemoveFeature);
        assert_eq!(chop.is_err(), major);
    }
}
