use super::*;
use c6_rules::{Device, WeaponProject};
use c6_sim::combat::weapons::{Launcher, Strike, maintenance};
use c6_sim::{DiplomacyOrder, UnitOrder};
use c6_state::ProductionItem;

#[test]
fn projects_spend_uranium_and_launch_respects_radius_and_fallout_duration() {
    let (rules, ids) = stock_rules();
    for device in [Device::Nuclear, Device::Thermonuclear] {
        let project = |weapon| {
            rules
                .projects
                .iter()
                .find(|p| p.weapon == Some(weapon))
                .unwrap()
        };
        let unlock = project(WeaponProject::Unlock(device));
        let build = project(WeaponProject::Produce(device, ids.uranium));
        let (mut sim, (city, inside, outside, engineer)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 3);
            let city = found(w, B, 10);
            w.set_war(A, B, true);
            let mut p = w.player_mut(A).unwrap();
            p.insert_tech(ids.rocketry);
            p.insert_tech(unlock.prereq_tech.unwrap());
            let rt = SimRuntime::rebuild(w.state());
            let program = ProductionItem::Project(unlock.kind);
            let item = ProductionItem::Project(build.kind);
            assert!(economy::can_produce(rules, w.state(), home, item).is_err());
            if device == Device::Thermonuclear {
                assert!(economy::can_produce(rules, w.state(), home, program).is_err());
                w.edit_arsenal(A, |a| a.weapon_programs[Device::Nuclear as usize] = true);
            }
            assert!(economy::can_produce(rules, w.state(), home, program).is_ok());
            economy::complete_item(rules, w, &rt, home, program);
            assert!(economy::can_produce(rules, w.state(), home, program).is_err());
            assert!(economy::can_produce(rules, w.state(), home, item).is_err());
            w.player_mut(A).unwrap().strategic_stock_mut()[ids.uranium.index()] = device.cost();
            assert!(economy::can_produce(rules, w.state(), home, item).is_ok());
            economy::complete_item(rules, w, &rt, home, item);
            let p = w.state().players().get(A).unwrap();
            assert_eq!(p.strategic_amount(ids.uranium), 0);
            assert_eq!(maintenance(p), device.upkeep());
            assert_eq!(p.ages.era_score, 2);
            w.edit_city(city, |c| {
                c.population = 10;
                c.worked_plots = vec![plot(9), plot(11)];
            });
            let engineer = spawn(w, A, ids.military_engineer, 4);
            spawn(w, A, ids.scout, 8);
            let inside = spawn(w, B, ids.warrior, 10 + device.radius());
            let outside = spawn(w, B, ids.warrior, 11 + device.radius());
            (city, inside, outside, engineer)
        });
        let order = Command::Launch(Strike {
            device,
            launcher: Launcher::Silo(plot(4)),
            target: plot(10),
        });
        let before = sim.snapshot();
        assert!(sim.execute(A, order.clone()).is_err());
        assert_eq!(sim.state(), &before);
        sim.execute(
            A,
            Command::Unit(UnitOrder::ImproveTile {
                builder: engineer,
                improvement: ids.missile_silo,
            }),
        )
        .unwrap();
        sim.execute(A, order.clone()).unwrap();
        assert!(sim.execute(A, order).is_err());
        let state = sim.state();
        assert_eq!(state.players().get(A).unwrap().arsenal.weapons, [0, 0]);
        assert!(state.units().get(inside).is_none());
        assert!(state.units().get(outside).is_some());
        assert_eq!(state.cities().get(city).unwrap().population, 8);
        assert_eq!(state.fallout(plot(10 + device.radius())), device.duration());
        assert_eq!(state.fallout(plot(11 + device.radius())), 0);
        let mut state = sim.snapshot();
        let mut log = DeltaLog::new();
        state.world_mut(&mut log).set_turn(device.duration() + 1);
        assert!(!state.has_fallout());
    }
}

#[path = "weapons/blast.rs"]
mod blast;
#[path = "weapons/delivery.rs"]
mod delivery;

fn kind(key: &str) -> UnitKind {
    stock_rules()
        .0
        .units
        .iter()
        .find(|u| u.key == key)
        .unwrap()
        .kind
}
fn arm(w: &mut WorldMut<'_>) {
    w.edit_arsenal(A, |a| a.weapons = [2, 1]);
    w.update_player_sight(A, |p, _, _| {
        for x in 1..23 {
            p.discovered.insert(plot(x).index());
        }
    });
}
fn silo(w: &mut WorldMut<'_>) -> Strike {
    found(w, A, 3);
    arm(w);
    w.set_improvement(plot(4), stock_rules().1.missile_silo);
    Strike {
        device: Device::Nuclear,
        launcher: Launcher::Silo(plot(4)),
        target: plot(10),
    }
}
fn launch(sim: &mut Simulator, strike: Strike, intercepted: bool) -> Vec<GameEvent> {
    let report = sim.execute(A, Command::Launch(strike)).unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|e| matches!(e,GameEvent::DeviceLaunched{intercepted:i,..} if *i==intercepted))
    );
    report.events
}

#[test]
fn a_formal_war_option_does_not_permit_a_surprise_launch_against_canada() {
    use c6_state::diplomacy::WarCause;
    let (mut sim, strike) = scenario(&[PlayerKind::Major; 2], |w| {
        let strike = silo(w);
        found(w, B, 10);
        w.set_met(A, B);
        w.set_turn(10);
        w.player_mut(B)
            .unwrap()
            .set_leader(Some(c6_rules::Leader::Laurier));
        strike
    });
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
    )
    .unwrap();
    let mut sim = super::pacts::reload(&sim, A, 15);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.can_declare_war_with_cause(B, WarCause::Formal));
    assert!(!v.can_declare_war_with_cause(B, WarCause::Surprise));
    assert!(
        c6_sim::combat::weapons::forecast(
            sim.rules(),
            sim.stock_ids(),
            sim.state(),
            sim.runtime(),
            A,
            strike
        )
        .is_err()
    );
    assert!(sim.execute(A, Command::Launch(strike)).is_err());
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    launch(&mut sim, strike, false);
    assert_eq!(
        sim.state().diplomacy().war_cause(A, B),
        Some(WarCause::Formal)
    );
}

#[test]
fn successful_detonation_qualifies_a_nuclear_emergency() {
    use c6_state::congress::{EmergencyKey, EmergencyKind};
    let (mut sim, strike) = scenario(&[PlayerKind::Major; 3], |w| {
        let strike = silo(w);
        found(w, B, 10);
        found(w, C, 18);
        w.set_war(A, B, true);
        w.set_met(A, C);
        strike
    });
    launch(&mut sim, strike, false);
    assert_eq!(
        sim.state()
            .congress()
            .emergency(EmergencyKey {
                kind: EmergencyKind::Nuclear,
                target: A
            })
            .unwrap()
            .entrants
            .len(),
        2
    );
}
