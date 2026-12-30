//! Workspace-wide determinism, snapshot-resume, runtime-oracle, atomic-rejection,
//! and fog-of-war contract tests.

use c6_ai::{HeuristicPolicy, MatchRunner, MatchSnapshot, Policy};
use c6_core::PlayerId;
use c6_core::{BeliefId, GovernmentKind, ResourceKind, UnitKind};
use c6_sim::{
    CityOrder, CombatOrder, DiplomacyOrder, MovementOrder, ProgressionOrder, ReligionOrder,
    UnitOrder,
};
use c6_sim::{Command, MapProfile, MatchConfig, Simulator};
use c6_view::PlayerView;

#[path = "invariants/duel.rs"]
mod duel;

fn make_runner(seed: u64, verify_runtime: bool) -> MatchRunner {
    let cfg = MatchConfig {
        content: c6_rules::Content::INSTALLED,
        seed,
        map_seed: seed,
        profile: MapProfile::DuelPangaea,
        major_players: 2,
        city_states: 2,
        barbarians: true,
        tribal_villages: true,
        turn_limit: 100,
    };
    let sim = Simulator::new_stock(cfg).with_runtime_verification(verify_runtime);
    let policies: Vec<Box<dyn Policy>> = vec![
        Box::new(HeuristicPolicy::new()),
        Box::new(HeuristicPolicy::new()),
    ];
    MatchRunner::new(sim, policies)
}

#[test]
fn self_play_is_bit_deterministic_and_runtime_oracle_holds() {
    for seed in [77, 123] {
        let mut a = make_runner(seed, true);
        let mut b = make_runner(seed, false);
        let sa = a.run_until(35).unwrap();
        let sb = b.run_until(35).unwrap();
        if seed == 77 && sa.turns_completed < 30 {
            let result = a
                .sim
                .state()
                .victory()
                .expect("an early finish must have a winner");
            assert_eq!(result.kind, c6_sim::state::VictoryKind::Domination);
            for (_, p) in a
                .sim
                .state()
                .players()
                .iter()
                .filter(|(_, p)| p.kind == c6_sim::state::PlayerKind::Major)
            {
                assert_eq!(
                    a.sim
                        .state()
                        .cities()
                        .get(p.original_capital)
                        .unwrap()
                        .owner,
                    result.winner
                );
            }
        } else {
            assert!(sa.turns_completed >= 30);
        }
        assert_eq!(sa.commands_executed, sb.commands_executed);
        assert_eq!(a.sim.state(), b.sim.state());
        assert_eq!(a.npc_driver.state(), b.npc_driver.state());
    }
}

#[test]
fn mid_match_binary_and_json_snapshot_resume_matches_uninterrupted_run() {
    let mut continuous = make_runner(123, false);
    continuous.run_until(30).unwrap();

    // Resume the same mid-match state through both wire formats.
    let mut split = make_runner(123, false);
    split.run_until(15).unwrap();
    let json = serde_json::to_string(&split.snapshot()).unwrap();
    let binary = bincode::serialize(&split.snapshot()).unwrap();
    for restored in [
        serde_json::from_str::<MatchSnapshot>(&json).unwrap(),
        bincode::deserialize(&binary).unwrap(),
    ] {
        let mut resumed = MatchRunner::from_snapshot(
            restored,
            vec![
                Box::new(HeuristicPolicy::new()),
                Box::new(HeuristicPolicy::new()),
            ],
            true,
        );
        resumed.run_until(30).unwrap();

        assert_eq!(resumed.sim.state(), continuous.sim.state());
        assert_eq!(resumed.npc_driver.state(), continuous.npc_driver.state());
    }
}

#[test]
fn rejected_command_mutates_zero_state_and_fog_redacts_unseen_enemies() {
    let mut sim = Simulator::new_stock(MatchConfig {
        content: c6_rules::Content::INSTALLED,
        seed: 5,
        map_seed: 5,
        profile: MapProfile::DuelPangaea,
        major_players: 2,
        city_states: 1,
        barbarians: true,
        tribal_villages: true,
        turn_limit: 50,
    });

    let p0 = PlayerId::new(0);
    let p1 = PlayerId::new(1);
    let before = sim.snapshot();

    // Wrong actor command must be rejected with zero mutation.
    assert!(sim.trace_decision(p1, Command::EndTurn).is_err());
    assert_eq!(sim.state(), &before);

    // Invalid declare war before meeting must be rejected with zero mutation.
    assert!(
        sim.trace_decision(
            p0,
            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: p1 })
        )
        .is_err()
    );
    assert_eq!(sim.state(), &before);

    // Fog of war: Player 0 must not see foreign units on non-visible plots.
    let view = PlayerView::from_simulator(&sim, p0).unwrap();
    for u in view.visible_foreign_units() {
        assert!(view.is_visible(u.plot));
    }
}

#[test]
fn phase2_pantheon_upgrade_pillage_and_governor_mechanics() {
    use c6_core::{MovementPoints, UnitId};
    use c6_rules::{GovernorKind, Terrain, stock_rules};
    use c6_sim::state::{Board, GameState, Player, PlayerKind, StandingOrder, Unit};
    use std::sync::Arc;

    let rules = stock_rules();
    let mut state = GameState::new(
        11,
        11,
        100,
        Board::new(12, 8, false, Terrain::Grassland),
        rules.wonders.len(),
    );
    let mut context = c6_sim::SimRuntime::setup();
    let (p0, p1, u_warrior, u_pillager) = {
        let mut w = state.world_mut(&mut context);
        let p0 = w.add_player(Player::new(
            PlayerId::NONE,
            "Rome".into(),
            PlayerKind::Major,
            96,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            GovernmentKind::Chiefdom,
        ));
        let p1 = w.add_player(Player::new(
            PlayerId::NONE,
            "Greece".into(),
            PlayerKind::Major,
            96,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            GovernmentKind::Chiefdom,
        ));
        // Give p0 faith for pantheon, iron working + gold + iron for warrior->swordsman upgrade, and a governor title.
        if let Some(p) = w.player_mut(p0) {
            p.set_faith(3000);
            p.set_gold(30_000);
            p.techs.insert(c6_core::TechKind::IronWorking.index());
            p.strategic_stock[ResourceKind::Iron.index()] = 20;
            p.set_governor_titles(1);
        }
        let s0 = w.state().board().geometry().plot_at(2, 3).unwrap();
        let s1 = w.state().board().geometry().plot_at(8, 3).unwrap();
        let mp = MovementPoints::from_whole(2);
        let mk = |owner, kind, plot| Unit {
            id: UnitId::NONE,
            tribe: None,
            owner,
            kind,
            plot,
            hp: 100,
            movement: mp,
            movement_start: mp,
            has_moved: false,
            moved_into_zoc: false,
            attacks_remaining: 1,
            charges: 1,
            xp: 0,
            level: 0,
            promotions: Default::default(),
            promotion_choices: None,
            formation: Default::default(),
            escort: None,
            fortified_turns: 0,
            embarked: false,
            fuel_penalty: 0,
            standing_order: StandingOrder::None,
            avoid_capture: false,
            acted_this_turn: false,
            eligible_to_heal: true,
            religion: None,
        };
        let set0 = w.spawn_unit(mk(p0, UnitKind::Settler, s0));
        let set1 = w.spawn_unit(mk(p1, UnitKind::Settler, s1));
        c6_sim::lifecycle::apply_found_city(&mut w, p0, set0, s0, "Rome".into());
        c6_sim::lifecycle::apply_found_city(&mut w, p1, set1, s1, "Athens".into());

        // Place p0 warrior inside own territory (upgrade test) and another p0 warrior on p1's mine (pillage test).
        let u_warrior = w.spawn_unit(mk(p0, UnitKind::Warrior, s0));
        let enemy_mine_plot = w
            .state()
            .board()
            .geometry()
            .neighbor(s1, c6_core::Direction::West)
            .unwrap();
        w.set_improvement(enemy_mine_plot, c6_core::ImprovementKind::Mine);
        let u_pillager = w.spawn_unit(mk(p0, UnitKind::Warrior, enemy_mine_plot));
        w.set_war(p0, p1, true);
        (p0, p1, u_warrior, u_pillager)
    };
    let _ = p1;

    let mut sim = Simulator::from_parts(Arc::clone(rules), state).with_runtime_verification(true);
    let cap0 = sim.state().players().get(p0).unwrap().capital;

    // 1. Pantheon deducts 25 faith (3000 -> 500) and claims belief.
    sim.trace_decision(
        p0,
        Command::Religion(ReligionOrder::FoundPantheon {
            belief: BeliefId::FertilityRites,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(p0).unwrap().faith, 500);
    assert_eq!(
        sim.state().players().get(p0).unwrap().pantheon,
        Some(BeliefId::FertilityRites)
    );

    // 2. Governor assignment consumes title and boosts loyalty.
    sim.trace_decision(
        p0,
        Command::Progression(ProgressionOrder::AssignGovernor {
            governor: GovernorKind::Magnus,
            city: cap0,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(p0).unwrap().governor_titles, 0);
    assert!(c6_sim::diplomacy::loyalty::city_has_governor(
        sim.state(),
        cap0
    ));

    // 3. Upgrade Warrior (cost 40) -> Swordsman (cost 90): gold = 10 + 2*50 = 110g (11000 hundredths), 20 iron.
    let report = sim
        .trace_decision(
            p0,
            Command::Unit(UnitOrder::UpgradeUnit { unit: u_warrior }),
        )
        .unwrap();
    assert!(sim.state().units().get(u_warrior).is_none());
    let replacement = report
        .iter()
        .find_map(|e| match e {
            c6_sim::Observation::UnitUpgraded {
                previous,
                replacement,
            } if *previous == u_warrior => Some(*replacement),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        sim.state().units().get(replacement).unwrap().kind,
        UnitKind::Swordsman
    );
    assert_eq!(sim.state().players().get(p0).unwrap().gold, 19_000);
    assert_eq!(
        sim.state()
            .players()
            .get(p0)
            .unwrap()
            .strategic_amount(ResourceKind::Iron),
        0
    );

    // 4. Pillage enemy Mine awards gold and marks improvement pillaged.
    let gold_before = sim.state().players().get(p0).unwrap().gold;
    sim.trace_decision(
        p0,
        Command::Combat(CombatOrder::Pillage { unit: u_pillager }),
    )
    .unwrap();
    assert!(sim.state().players().get(p0).unwrap().gold > gold_before);
    let mine_plot = sim.state().units().get(u_pillager).unwrap().plot;
    assert!(sim.state().board().is_improvement_pillaged(mine_plot));
}

#[test]
fn phase3_trade_routes_religion_and_religious_victory() {
    use c6_core::{MovementPoints, UnitId};
    use c6_rules::{Terrain, stock_rules};
    use c6_sim::state::{
        Board, District, GameState, Player, PlayerKind, StandingOrder, Unit, VictoryKind,
    };
    use std::sync::Arc;

    let rules = stock_rules();
    let mut state = GameState::new(
        21,
        21,
        100,
        Board::new(14, 8, false, Terrain::Grassland),
        rules.wonders.len(),
    );
    let mut context = c6_sim::SimRuntime::setup();
    let (p0, p1, trader, prophet, city1) = {
        let mut w = state.world_mut(&mut context);
        let p0 = w.add_player(Player::new(
            PlayerId::NONE,
            "Spain".into(),
            PlayerKind::Major,
            112,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            GovernmentKind::Chiefdom,
        ));
        let p1 = w.add_player(Player::new(
            PlayerId::NONE,
            "France".into(),
            PlayerKind::Major,
            112,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            GovernmentKind::Chiefdom,
        ));
        if let Some(p) = w.player_mut(p0) {
            p.trade_capacity = 1;
            p.set_faith(30_000);
        }
        let s0 = w.state().board().geometry().plot_at(2, 3).unwrap();
        let s1 = w.state().board().geometry().plot_at(6, 3).unwrap();
        let mp = MovementPoints::from_whole(4);
        let mk = |owner, kind, plot, charges| Unit {
            id: UnitId::NONE,
            tribe: None,
            owner,
            kind,
            plot,
            hp: 100,
            movement: mp,
            movement_start: mp,
            has_moved: false,
            moved_into_zoc: false,
            attacks_remaining: 0,
            charges,
            xp: 0,
            level: 0,
            promotions: Default::default(),
            promotion_choices: None,
            formation: Default::default(),
            escort: None,
            fortified_turns: 0,
            embarked: false,
            fuel_penalty: 0,
            standing_order: StandingOrder::None,
            avoid_capture: false,
            acted_this_turn: false,
            eligible_to_heal: true,
            religion: None,
        };
        let set0 = w.spawn_unit(mk(p0, UnitKind::Settler, s0, 1));
        let set1 = w.spawn_unit(mk(p1, UnitKind::Settler, s1, 1));
        let c0 = c6_sim::lifecycle::apply_found_city(&mut w, p0, set0, s0, "Madrid".into());
        let c1 = c6_sim::lifecycle::apply_found_city(&mut w, p1, set1, s1, "Paris".into());

        // Give Madrid a completed Holy Site.
        let hs_plot = w
            .state()
            .board()
            .geometry()
            .neighbor(s0, c6_core::Direction::East)
            .unwrap();
        w.insert_district(District {
            construction_cost: 0,
            suspended_progress: 0,
            suspended_fraction: 0,
            repair_air_slots: 0,
            extra_regional_range: 0,
            extra_regional_production: 0,
            extra_regional_entertainment: 0,
            strikes_remaining: 0,
            last_damage_turn: None,
            id: c6_core::DistrictId::NONE,
            city: c0,
            kind: c6_core::DistrictKind::HolySite,
            plot: hs_plot,
            completed: true,
            pillaged: false,
            hp: 0,
            max_hp: 0,
            outer_hp: 0,
            outer_max_hp: 0,
        });
        w.add_city_building(c0, c6_core::BuildingKind::Shrine);
        let trader = w.spawn_unit(mk(p0, UnitKind::Trader, s0, 0));
        w.player_mut(p0).unwrap().pantheon = Some(BeliefId::GodOfCraftsmen);
        let prophet = w.spawn_unit(mk(p0, UnitKind::GreatProphet, hs_plot, 1));
        w.set_met(p0, p1);
        w.update_player_sight(p0, |p, b, _| {
            for i in 0..b.plot_count() {
                p.discovered.insert(i);
            }
        });
        (p0, p1, trader, prophet, c1)
    };
    let _ = p1;

    let mut sim = Simulator::from_parts(Arc::clone(rules), state).with_runtime_verification(true);
    let c0 = sim.state().players().get(p0).unwrap().capital;

    // 1. Establish international trade route Madrid -> Paris. The Trader takes its first step immediately.
    sim.trace_decision(
        p0,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination: city1,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().trade_routes().len(), 1);
    assert!(c6_sim::economy::trade::city_trade_route_yields(sim.rules(), sim.state(), c0).gold > 0);

    // 2. Found Religion with Great Prophet at Holy Site -> Madrid becomes Holy City!
    sim.trace_decision(
        p0,
        Command::Religion(ReligionOrder::FoundReligion {
            prophet,
            founder_belief: BeliefId::Tithe,
            follower_belief: BeliefId::ChoralMusic,
        }),
    )
    .unwrap();
    let rel_id = sim.state().players().get(p0).unwrap().religion.unwrap();
    assert_eq!(
        sim.state().cities().get(c0).unwrap().majority_religion(),
        Some(rel_id)
    );

    // 3. Purchase Missionary with Faith (150 Faith = 15000), walk to Paris, Spread Religion -> Religious Victory!
    sim.trace_decision(
        p0,
        Command::City(CityOrder::PurchaseFaith {
            city: c0,
            unit: UnitKind::Missionary,
        }),
    )
    .unwrap();
    let miss_id = sim
        .state()
        .players()
        .get(p0)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&uid| sim.state().units().get(uid).unwrap().kind == UnitKind::Missionary)
        .unwrap();
    assert!(sim.state().units().get(miss_id).unwrap().movement.is_zero());
    let mut rng = sim.state().rng().policy;
    for actor in [p0, p1] {
        while !sim.obligations(actor).is_empty() {
            let view = PlayerView::from_simulator(&sim, actor).unwrap();
            let cmd = HeuristicPolicy::new().choose_command(&view, &mut rng);
            sim.trace_decision(actor, cmd).unwrap();
        }
        sim.trace_decision(actor, Command::EndTurn).unwrap();
    }
    // Move Missionary 3 steps along Ancient Road to adjacent to Paris (1 MP left) and Spread Religion!
    let adjacent_to_paris = sim.state().board().geometry().plot_at(5, 3).unwrap();
    sim.trace_decision(
        p0,
        Command::Movement(MovementOrder::MoveTo {
            unit: miss_id,
            destination: adjacent_to_paris,
        }),
    )
    .unwrap();
    sim.trace_decision(
        p0,
        Command::Religion(ReligionOrder::SpreadReligion { unit: miss_id }),
    )
    .unwrap();
    assert_eq!(
        sim.state().victory().map(|v| v.kind),
        Some(VictoryKind::Religion)
    );
}

#[test]
fn nonspatial_writes_preserve_the_position_index() {
    let sim = Simulator::new_stock(MatchConfig::default());
    let mut state = sim.snapshot();
    let actor = state.active_player();
    let unit = state.players().get(actor).unwrap().units[0];
    let origin = state.units().get(unit).unwrap().plot;
    let to = state
        .board()
        .geometry()
        .neighbors_raw(origin)
        .into_iter()
        .find(|p| p.is_some())
        .unwrap();
    let mut runtime = c6_sim::SimRuntime::rebuild(&state);
    let mut w = state.world_mut(&mut runtime);
    w.move_unit(unit, to);
    assert!(w.runtime().units_at(to).any(|u| u == unit));
    w.player_mut(actor).unwrap().gold += 100;
    w.set_turn(10);
    w.gameplay_rng().below(10);
    assert_eq!(state.turn(), 10);
    runtime.verify_matches_rebuild(&state).unwrap();
}

#[test]
fn sync_random_stream_is_raw_seeded_and_round_trips_without_touching_map_or_policy() {
    use c6_core::{RngStreams, StockRng};
    let mut streams = RngStreams::new(0x1_0000_0001, 19);
    let original = streams;
    assert_eq!(streams.gameplay, StockRng::from_seed(1));
    assert_eq!(streams.gameplay.below(0), 0);
    assert_eq!(streams.gameplay.below(1), 0);
    assert_eq!(streams.gameplay.call_count(), 2);
    let binary = bincode::serialize(&streams).unwrap();
    let json = serde_json::to_vec(&streams).unwrap();
    for mut saved in [
        bincode::deserialize::<RngStreams>(&binary).unwrap(),
        serde_json::from_slice(&json).unwrap(),
    ] {
        assert_eq!(saved.gameplay.below(12), 1);
        assert_eq!(saved.gameplay.below(100), 76);
        assert_eq!(saved.gameplay.call_count(), 4);
        assert_eq!((saved.map, saved.policy), (original.map, original.policy));
    }
}
