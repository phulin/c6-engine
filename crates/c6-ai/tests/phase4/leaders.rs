use super::*;
use c6_core::{TechKind, UnitKind};
use c6_rules::{Leader, Unlock};
use c6_sim::MatchConfig;
use c6_sim::{MovementOrder, UnitOrder};

fn next_round(sim: &mut Simulator) {
    for _ in 0..sim.state().players().len() {
        let actor = sim.state().active_player();
        sim.execute(actor, Command::EndTurn).unwrap();
        if sim.state().active_player() == A {
            return;
        }
    }
    panic!("turn did not return to the first player");
}

fn open(leader: Leader) -> (Simulator, CityId) {
    let mut sim = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        c6_sim::StockSetup {
            leaders: &[leader],
            ..Default::default()
        },
    )
    .unwrap()
    .with_runtime_verification(true);
    let settler = sim.state().players().get(A).unwrap().units[0];
    if leader == Leader::Kupe {
        let start = sim.state().units().get(settler).unwrap();
        assert!(start.embarked);
        assert_eq!(sim.state().board().terrain(start.plot), Terrain::Ocean);
        assert_eq!(start.movement, MovementPoints::from_whole(4));
        let b = sim.state().board();
        let mut rt = SimRuntime::rebuild(sim.state());
        let path = b
            .geometry()
            .neighborhood(start.plot, b.geometry().width())
            .filter(|&p| b.is_passable_land(p) && b.natural_wonder(p).is_none())
            .find_map(|goal| {
                c6_sim::movement::route(
                    sim.rules(),
                    sim.state(),
                    &mut rt,
                    settler,
                    goal,
                    c6_sim::movement::NavView::Actual,
                    b.plot_count() * 4,
                )
                .map(<[_]>::to_vec)
            })
            .unwrap();
        let mut turn = 0;
        for step in path {
            let to = step.plot;
            while turn < step.turn {
                next_round(&mut sim);
                turn += 1;
            }
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit { unit: settler, to }),
            )
            .unwrap();
            assert_eq!(
                sim.state().units().get(settler).unwrap().movement,
                step.remaining
            );
        }
        if sim.state().units().get(settler).unwrap().movement.is_zero() {
            next_round(&mut sim);
        }
        assert!(!sim.state().units().get(settler).unwrap().embarked);
    }
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Capital".into(),
        }),
    )
    .unwrap();
    let city = sim.state().players().get(A).unwrap().capital;
    (sim, city)
}

#[test]
fn every_leader_has_a_legal_start_and_typed_unlocks() {
    let rules = stock_rules();
    for l in Leader::ALL {
        let (sim, city) = open(l);
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.leader, Some(l));
        assert_eq!(sim.state().players().get(B).unwrap().leader, None);
        for &unlock in &rules.leader(Some(l)).unwrap().unlocks {
            match unlock {
                Unlock::Unit(k, _) => assert!(
                    rules.unit(k).flags.unique && p.unique_units.contains(k.index()),
                    "{l:?} {k:?}"
                ),
                Unlock::Building(k, _) => assert!(
                    rules.building(k).unique && p.unique_buildings.contains(k.index()),
                    "{l:?} {k:?}"
                ),
                Unlock::District(k, _) => assert!(
                    rules.district(k).unique && p.unique_districts.contains(k.index()),
                    "{l:?} {k:?}"
                ),
            }
        }
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(
            c.has_building(c6_core::BuildingKind::Monument),
            l == Leader::Trajan
        );
        if l == Leader::Kupe {
            assert_eq!(c.population, 2);
            assert!(p.has_tech(TechKind::Sailing) && p.has_tech(TechKind::Shipbuilding));
            assert!(
                p.units
                    .iter()
                    .any(|&id| sim.state().units().get(id).unwrap().kind == UnitKind::Builder)
            );
        }
        if l == Leader::Dido {
            assert!(p.tech_boosts.contains(TechKind::Writing.index()));
        }
    }
}

#[test]
fn roman_legion_replaces_swordsmen_in_both_production_and_upgrade_after_reload() {
    use c6_sim::state::ProductionItem::Unit;
    let (sim, city) = open(Leader::Trajan);
    let rules = stock_rules();
    let legion = rules
        .leader(Some(Leader::Trajan))
        .unwrap()
        .unit(UnitKind::Swordsman);
    assert_ne!(legion, UnitKind::Swordsman);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let p = w.player_mut(A).unwrap();
    p.techs.insert(TechKind::IronWorking.index());
    p.strategic_stock[c6_core::ResourceKind::Iron.index()] = 20;
    p.set_gold(100000);
    let warrior = p.units[0];
    let state = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
    let sim = Simulator::from_snapshot(state);
    let items = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .producible_items(city);
    assert!(items.contains(&Unit(legion)) && !items.contains(&Unit(UnitKind::Swordsman)));
    assert!(!items.contains(&Unit(UnitKind::Warrior)));
    let plan = economy::actions::prepare_upgrade(rules, sim.state(), A, warrior).unwrap();
    assert_eq!(plan.next_kind, legion);
}

#[test]
fn leader_and_civilization_bonuses_compose_and_are_owner_scoped() {
    use c6_rules::{Channel, TargetKind};
    use c6_sim::modifiers::{EvalContext, sum_i32};
    let (sim, _) = open(Leader::QinShiHuang);
    let bonus = |id, ch| {
        sum_i32(
            sim.rules(),
            sim.state(),
            TargetKind::Player,
            ch,
            &EvalContext::for_player(id),
        )
    };
    for ch in [Channel::EurekaPercent, Channel::InspirationPercent] {
        assert_eq!(bonus(A, ch) - bonus(B, ch), 10);
    }
    assert_eq!(
        bonus(A, Channel::BuilderCharges) - bonus(B, Channel::BuilderCharges),
        1
    );
    for d in &sim.rules().leaders {
        assert!(
            !d.abilities.is_empty() || !d.civilization_abilities.is_empty(),
            "{:?}",
            d.leader
        );
    }
}

#[test]
fn wounded_defender_activates_tomyris_in_both_forecast_and_kill_hook() {
    let (sim, (warrior, victim)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 15);
        w.set_war(A, B, true);
        let warrior = spawn(w, A, UnitKind::Warrior, 8);
        let victim = spawn(w, B, UnitKind::Warrior, 9);
        w.edit_unit(warrior, |u| u.hp = 50);
        w.edit_unit(victim, |u| u.hp = 1);
        (warrior, victim)
    });
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .player_mut(A)
        .unwrap()
        .leader = Some(Leader::Tomyris);
    let mut enhanced = Simulator::from_snapshot(state).with_runtime_verification(true);
    let forecast = |s: &Simulator| {
        PlayerView::from_simulator(s, A)
            .unwrap()
            .iter_legal_attacks(warrior)
            .next()
            .unwrap()
            .forecast
    };
    let before = forecast(&sim);
    let after = forecast(&enhanced);
    assert_eq!(before.attacker_strength + 5, after.attacker_strength);
    attack(&mut enhanced, warrior, 9);
    assert!(enhanced.state().units().get(victim).is_none());
    assert!(enhanced.state().units().get(warrior).unwrap().hp > 50);
}

#[test]
fn stock_roster_self_play_keeps_fast_and_rebuilt_state_identical() {
    for (i, pair) in Leader::ALL.chunks(2).enumerate() {
        let cfg = MatchConfig {
            seed: i as u64 + 10,
            map_seed: i as u64 + 10,
            turn_limit: 60,
            ..Default::default()
        };
        let run = |verify| {
            let sim = Simulator::new_stock_with_setup(
                cfg,
                c6_sim::StockSetup {
                    leaders: pair,
                    ..Default::default()
                },
            )
            .unwrap()
            .with_runtime_verification(verify);
            let mut runner = c6_ai::stock_heuristic_runner(sim);
            let stats = runner.run_until(60).unwrap_or_else(|e| {
                panic!("{pair:?} at turn {}: {e:?}", runner.sim.state().turn())
            });
            runner
                .sim
                .runtime()
                .verify_matches_rebuild(runner.sim.state())
                .unwrap();
            (stats.commands_executed, runner.sim.snapshot())
        };
        let (n, fast) = run(false);
        let (m, checked) = run(true);
        assert_eq!(n, m, "{pair:?}");
        assert!(fast == checked, "{pair:?} state diverged");
    }
}

#[test]
fn camp_grant_checks_active_pantheon_and_clamps_healing() {
    let rules = stock_rules();
    let rites = rules
        .beliefs
        .iter()
        .find(|b| b.key == "initiation_rites")
        .unwrap()
        .id;
    for enabled in [false, true] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 16);
            let unit = spawn(w, A, UnitKind::Warrior, 7);
            w.edit_unit(unit, |u| u.hp = 17);
            w.player_mut(A).unwrap().pantheon = enabled.then_some(rites);
            w.place_camp(plot(8), 1);
            unit
        });
        let before = sim.state().players().get(A).unwrap().faith;
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(8) }),
        )
        .unwrap();
        assert_eq!(
            sim.state().units().get(unit).unwrap().hp,
            if enabled { 100 } else { 17 }
        );
        assert_eq!(
            sim.state().players().get(A).unwrap().faith - before,
            if enabled { 5000 } else { 0 }
        );
    }
}

#[test]
fn scoped_player_edits_serialize_nested_subsystems() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |_| ());
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    {
        let mut w = state.world_mut(&mut context);
        let p = w.player_mut(A).unwrap();
        p.techs.insert(TechKind::new(72).index());
        p.active_policies_mut()
            .push(c6_core::PolicyKind::Discipline);
        p.ages.era_score = 25;
        p.space.space_stage = 2;
        p.arsenal.weapons[0] = 1;
    }
    let player = state.players().get(A).unwrap();
    let bytes = serde_json::to_vec(player).unwrap();
    assert_eq!(serde_json::from_slice::<Player>(&bytes).unwrap(), *player);
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["ages"]["era_score"], 25);
    assert_eq!(json["space"]["space_stage"], 2);
    assert_eq!(json["arsenal"]["weapons"][0], 1);
}

#[test]
fn obsolete_checkpoint_version_is_rejected_before_loading_catalog_ids() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |_| ());
    let mut bytes = bincode::serialize(sim.state()).unwrap();
    bytes[..4].copy_from_slice(&1u32.to_le_bytes());
    assert!(
        bincode::deserialize::<GameState>(&bytes)
            .unwrap_err()
            .to_string()
            .contains("unsupported snapshot version 1")
    );
}

#[test]
fn babylon_city_science_penalty_and_full_eureka_leave_inspirations_unchanged() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        let base = economy::city_yields(r, w.state(), city);
        w.player_mut(A).unwrap().leader = Some(Leader::Hammurabi);
        let reduced = economy::city_yields(r, w.state(), city);
        assert_eq!(reduced.science, base.science / 2);
        assert_eq!(reduced.culture, base.culture);
        assert!(c6_sim::progression::boost_tech(w, A, TechKind::Writing));
        assert!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .has_tech(TechKind::Writing)
        );
        let civic = r
            .civics
            .iter()
            .find(|c| c.key == "craftsmanship")
            .unwrap()
            .kind;
        assert!(c6_sim::progression::boost_civic(w, A, civic));
        let player = w.state().players().get(A).unwrap();
        assert!(!player.has_civic(civic));
        assert!(player.civic_progress[civic.index()] > 0);
    });
}

#[test]
fn joao_extends_both_civilian_and_combat_vision_by_one_ring() {
    let r = stock_rules();
    for kind in [UnitKind::Warrior, UnitKind::Builder] {
        let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            w.player_mut(A).unwrap().leader = Some(Leader::Joao);
            spawn(w, A, kind, 3);
            spawn(w, B, kind, 16);
        });
        let base = u32::from(r.unit(kind).sight);
        let a = PlayerView::from_simulator(&sim, A).unwrap();
        let b = PlayerView::from_simulator(&sim, B).unwrap();
        assert!(a.is_visible(plot(3 + base + 1)));
        assert!(!a.is_visible(plot(3 + base + 2)));
        assert!(b.is_visible(plot(16 + base)));
        assert!(!b.is_visible(plot(16 + base + 1)));
    }
}

#[path = "leaders/appeal_rings.rs"]
mod appeal_rings;
#[path = "leaders/gaul.rs"]
mod gaul;
#[path = "leaders/rome.rs"]
mod rome;

#[path = "leaders/mali.rs"]
mod mali;
#[path = "leaders/vietnam.rs"]
mod vietnam;
