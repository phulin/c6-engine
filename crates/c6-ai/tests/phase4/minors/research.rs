use super::npc_order;
use crate::*;
use PlayerKind::*;
use c6_ai::NpcDriver;

fn restore(driver: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
    )
}

#[test]
fn tech_goal_survives_selecting_a_prerequisite_then_choosing_a_civic() {
    let (r, ids) = stock_rules();
    let (mut sim, _) = scenario(&[Major, Major, FreeCities], |w| {
        found(w, A, 2);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        let mut p = w.player_mut(C).unwrap();
        // Finish the other early branches without making a terminal leaf
        // immediately available. An available leaf beats a deferred goal.
        loop {
            let before = p.techs;
            for d in &r.techs {
                if d.kind != ids.pottery
                    && matches!(d.era, c6_rules::Era::Ancient | c6_rules::Era::Classical)
                    && d.prereqs.0 & !p.techs.0 == 0
                {
                    p.insert_tech(d.kind);
                }
            }
            if before == p.techs {
                break;
            }
        }
        p.tech_progress_mut()[ids.pottery.index()] = 2400;
        p.tech_progress_mut()[ids.writing.index()] = 4900;
    });
    let mut driver = NpcDriver::new();
    let policy = sim.state().rng().policy;
    let decision = driver.decide(&sim);
    let first = decision.command().clone();
    assert_eq!(
        first,
        Command::Progression(ProgressionOrder::ChooseTech { tech: ids.pottery })
    );
    assert_eq!(
        driver.state().seats[C.index()].research_target,
        Some(ids.writing)
    );
    sim.execute_decision(C, decision).unwrap();
    let mut cold = restore(&driver);
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let decision = driver.decide_from_view(&view);
    let second = decision.command().clone();
    assert_eq!(decision, cold.decide_from_view(&view));
    assert_eq!(
        second,
        Command::Progression(ProgressionOrder::ChooseCivic {
            civic: ids.c_code_of_laws
        })
    );
    assert_eq!(driver.state(), cold.state());
    sim.execute_decision(C, decision).unwrap();
    assert_eq!(sim.state().rng().policy, policy);
}

#[test]
fn observer_ages_each_type_once_per_activation_and_keeps_an_empty_location() {
    let ids = stock_rules().1;
    let (sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        spawn(w, A, ids.warrior, 9)
    });
    let mut ai = NpcDriver::new();
    npc_order(&sim, &mut ai);
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    s.world_mut(&mut log)
        .edit_unit(unit, |u| u.kind = ids.swordsman);
    for i in 1..=23 {
        let mut w = s.world_mut(&mut log);
        w.set_turn(1 + 3 * i);
        if i == 2 {
            w.move_unit(unit, plot(3));
        }
        let mut rt = SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
        let sim = Simulator::from_snapshot(s.clone());
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.is_visible(plot(9)));
        if i >= 2 {
            assert!(!v.is_visible(plot(3)));
        }
        ai = restore(&ai);
        npc_order(&sim, &mut ai);
        let reports = &ai.state().seats[C.index()].observations;
        for (kind, age) in [(ids.warrior, i), (ids.swordsman, i - 1)] {
            assert_eq!(
                reports
                    .iter()
                    .find(|s| s.unit() == unit && s.kind() == kind)
                    .map(|s| s.last_seen()),
                (age <= 21).then_some((plot(9), age as u8))
            );
        }
    }
}

#[test]
fn combat_report_uses_the_attack_location_and_only_the_defender_receives_it() {
    let ids = stock_rules().1;
    let (mut sim, attacker) = scenario(&[Major, Major, CityState, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        found(w, C, 15);
        found(w, PlayerId::new(3), 6);
        w.set_war(A, C, true);
        spawn(w, C, ids.warrior, 12);
        spawn(w, A, ids.archer, 10)
    });
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker,
            plot: plot(12),
            mode: AttackMode::Ranged,
        }),
    )
    .unwrap();
    let mut s: GameState = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.move_unit(attacker, plot(4));
    w.set_active_player(C);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
    let mut sim = Simulator::from_snapshot(s);
    for other in [A, B, PlayerId::new(3)] {
        assert!(
            PlayerView::from_simulator(&sim, other)
                .unwrap()
                .combat_contacts()
                .is_empty()
        );
    }
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(!view.is_visible(plot(4)));
    let [contact] = view.combat_contacts() else {
        panic!("one attacking archer")
    };
    assert_eq!(
        (contact.unit, contact.owner, contact.plot),
        (attacker, A, plot(10))
    );
    let mut ai = NpcDriver::new();
    npc_order(&sim, &mut ai);
    let report = ai.state().seats[C.index()]
        .observations
        .iter()
        .find(|s| s.unit() == attacker)
        .unwrap();
    assert_eq!(report.last_seen(), (plot(10), 1));
    sim.execute(C, Command::EndTurn).unwrap();
    assert!(
        PlayerView::from_simulator(&sim, C)
            .unwrap()
            .combat_contacts()
            .is_empty()
    );
}

#[test]
fn deactivation_observes_a_new_unit_without_aging_the_opening_report() {
    let ids = stock_rules().1;
    let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        let guard = spawn(w, C, ids.archer, 10);
        w.edit_unit(guard, |u| u.hp = 90);
        spawn(w, A, ids.warrior, 9)
    });
    let mut ai = NpcDriver::new();
    for _ in 0..24 {
        let cmd = npc_order(&sim, &mut ai);
        let waiting = matches!(cmd, Command::Movement(MovementOrder::FortifyUnit { .. }));
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(C, cmd).unwrap();
        if waiting {
            break;
        }
    }
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.move_unit(unit, plot(3));
    let other = spawn(&mut w, B, ids.archer, 11);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
    let sim = Simulator::from_snapshot(s);
    let mut restored = restore(&ai);
    assert_eq!(npc_order(&sim, &mut restored), Command::EndTurn);
    let reports = &restored.state().seats[C.index()].observations;
    assert_eq!(
        reports
            .iter()
            .find(|s| s.unit() == unit)
            .unwrap()
            .last_seen(),
        (plot(9), 0)
    );
    assert_eq!(
        reports
            .iter()
            .find(|s| s.unit() == other)
            .unwrap()
            .last_seen(),
        (plot(11), 0)
    );
}

#[test]
fn unit_preview_adds_to_production_rate_without_changing_the_queue() {
    let (_, ids) = stock_rules();
    let (sim, city) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        let city = found(w, C, 10);
        w.set_active_player(C);
        city
    });
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let base = view
        .production_turns(city, c6_state::ProductionItem::Unit(ids.builder))
        .unwrap();
    assert_eq!(view.unit_turns_with_bonus(city, ids.builder, 0), Some(base));
    assert!(view.unit_turns_with_bonus(city, ids.builder, 30).unwrap() < base);
    assert!(view.own_city(city).unwrap().queue.is_empty());
    let foreign = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(foreign.unit_turns_with_bonus(city, ids.builder, 30), None);
    assert_eq!(foreign.settled_island_status(), None);
}
