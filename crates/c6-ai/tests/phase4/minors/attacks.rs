use super::*;
use c6_ai::NpcDriver;
use c6_core::UnitKind;
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::state::District;

const MINOR: &[PlayerKind] = &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState];

fn ready(s: &mut Simulator, ai: &mut NpcDriver) -> Command {
    loop {
        let decision = ai.decide_from_view(&PlayerView::from_simulator(s, C).unwrap());
        let cmd = decision.command().clone();
        match cmd {
            Command::Progression(_)
            | Command::City(
                CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    ..
                }
                | CityOrder::CancelProduction { .. },
            ) => {
                s.execute_decision(C, decision).unwrap();
            }
            _ => return cmd,
        }
    }
}

#[test]
fn defense_uses_combined_wounds_then_rechecks_district_after_city_kill() {
    let (mut s, (city, fort, weak, other)) = scenario(MINOR, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let city = found(w, C, 10);
        let center = w.state().board().district(plot(10)).unwrap();
        let template = *w.state().districts().get(center).unwrap();
        let fort = w.insert_district(District {
            city,
            kind: c6_core::DistrictKind::Encampment,
            plot: plot(9),
            hp: 100,
            max_hp: 100,
            outer_max_hp: 100,
            outer_hp: 100,
            strikes_remaining: 1,
            ..template
        });
        w.set_city_outer_max_hp(city, 100);
        w.set_city_strikes(city, 1);
        w.set_city_outer_hp(city, 100);
        w.set_war(C, A, true);
        let other = spawn(w, A, UnitKind::Warrior, 8);
        let weak = spawn(w, A, UnitKind::Warrior, 11);
        w.set_unit_hp(weak, 1);
        w.set_active_player(C);
        (city, fort, weak, other)
    });
    let mut ai = NpcDriver::new();
    let cmd = ready(&mut s, &mut ai);
    assert_eq!(
        cmd,
        Command::Combat(CombatOrder::Strike(StrikeSite::City(city), weak))
    );
    s.execute(C, cmd).unwrap();
    assert!(s.state().units().get(weak).is_none());
    let cmd = npc_order(&s, &mut ai);
    assert_eq!(
        cmd,
        Command::Combat(CombatOrder::Strike(StrikeSite::District(fort), other))
    );
    s.execute(C, cmd).unwrap();
}

#[test]
fn siege_preference_is_locked_only_by_an_improving_strike() {
    for siege_first in [true, false] {
        let (mut s, (city, target)) = scenario(MINOR, |w| {
            found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 10);
            w.set_city_outer_max_hp(city, 100);
            w.set_city_strikes(city, 1);
            w.set_city_outer_hp(city, 100);
            w.set_war(C, A, true);
            let siege = spawn(w, A, UnitKind::Catapult, if siege_first { 8 } else { 12 });
            let weak = spawn(w, A, UnitKind::Warrior, if siege_first { 12 } else { 8 });
            w.set_unit_hp(weak, 1);
            w.set_active_player(C);
            (city, if siege_first { siege } else { weak })
        });
        let cmd = ready(&mut s, &mut NpcDriver::new());
        assert_eq!(
            cmd,
            Command::Combat(CombatOrder::Strike(StrikeSite::City(city), target))
        );
        s.execute(C, cmd).unwrap();
    }
}

#[test]
fn bombard_before_ranged_then_healthiest_unit_and_live_retarget_after_reload() {
    let (mut s, (siege, healthy, hurt)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        w.place_camp(plot(10), 1);
        // Keep the volley stationary. On open ground the second-turn
        // planner can flank these targets before the first shot.
        for x in 7..=13 {
            for row in [2, 4] {
                w.set_terrain(PlotId::new(24 * row + x), Terrain::Mountain, false);
            }
        }
        // The center is occupied and lateral movement blocked. Use
        // adjacent one-range shooters so both meet their recruitment ring.
        let hurt = spawn(w, C, UnitKind::Slinger, 9);
        w.set_unit_hp(hurt, 70);
        let healthy = spawn(w, C, UnitKind::Slinger, 11);
        let siege = spawn(w, C, UnitKind::Catapult, 10);
        for x in [8, 12] {
            let id = spawn(w, A, UnitKind::Warrior, x);
            w.set_unit_hp(id, 1);
        }
        (siege, healthy, hurt)
    });
    let mut ai = NpcDriver::new();
    for (attacker, mode, x) in [
        (siege, AttackMode::Bombard, 8),
        (healthy, AttackMode::Ranged, 12),
    ] {
        if mode == AttackMode::Ranged {
            let finish = npc_order(&s, &mut ai);
            assert_eq!(
                finish,
                Command::Movement(MovementOrder::FinishMoves { unit: hurt })
            );
            s.execute(C, finish).unwrap();
            // Both assigned sources submit a final attack-enabled move even
            // though the bombardment has already removed their victim.
            for unit in [siege, hurt] {
                let advance = npc_order(&s, &mut ai);
                assert_eq!(
                    advance,
                    Command::Movement(MovementOrder::AttackMove {
                        unit,
                        destination: plot(8)
                    })
                );
                s.execute(C, advance).unwrap();
            }
        }
        let mut copy = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
        );
        let cmd = npc_order(&s, &mut ai);
        assert_eq!(cmd, npc_order(&s, &mut copy));
        assert_eq!(
            cmd,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode,
                plot: plot(x)
            })
        );
        s.execute(C, cmd).unwrap();
    }
}

#[test]
fn high_threat_precedes_capture_and_hidden_opponents_have_no_reverse_forecast() {
    let (mut s, (unit, hidden)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(10), 1);
        let unit = spawn(w, C, UnitKind::Warrior, 10);
        spawn(w, A, UnitKind::Builder, 9);
        spawn(w, A, UnitKind::Warrior, 11);
        w.set_active_player(C);
        (unit, spawn(w, A, UnitKind::Warrior, 19))
    });
    let v = PlayerView::from_simulator(&s, C).unwrap();
    assert!(v.visible_threat(hidden).is_none());
    assert!(
        v.own_unit(unit)
            .and_then(|u| v.forecast_return_at(unit, hidden, u.plot))
            .is_none()
    );
    let cmd = npc_order(&s, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::AttackMove {
            unit,
            destination: plot(11)
        })
    );
    s.execute(C, cmd).unwrap();
}

#[test]
fn ordinary_targets_require_favorable_return_exchange_and_capture_uses_live_unit() {
    for civilian in [true, false] {
        let (mut s, (unit, target)) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            w.set_active_player(C);
            let unit = spawn(w, C, UnitKind::Warrior, 10);
            let target = spawn(
                w,
                A,
                if civilian {
                    UnitKind::Builder
                } else {
                    UnitKind::Swordsman
                },
                11,
            );
            (unit, target)
        });
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&s, &mut ai);
        if civilian {
            assert_eq!(
                cmd,
                Command::Movement(MovementOrder::MoveUnit { unit, to: plot(11) })
            );
            s.execute(C, cmd).unwrap();
            assert!(s.state().units().get(target).is_none());
        } else {
            let v = PlayerView::from_simulator(&s, C).unwrap();
            let reply = v
                .own_unit(unit)
                .and_then(|u| v.forecast_return_at(unit, target, u.plot))
                .unwrap();
            assert!(reply.defender_damage > reply.attacker_damage);
            assert!(!matches!(cmd, Command::Combat(CombatOrder::Attack { .. })));
        }
    }
}

#[path = "volley.rs"]
mod volley;

#[path = "assault.rs"]
mod assault;

#[path = "exchange.rs"]
mod exchange;

#[path = "pillage.rs"]
mod pillage;

#[test]
fn civilian_capture_prefers_earlier_plots_then_first_eligible_responder() {
    let (mut sim, (first, earlier, later)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        // The first target in spawn order is out of reach of both
        // responders to the earlier plot, and vice versa.
        let later = spawn(w, A, UnitKind::Builder, 16);
        let earlier = spawn(w, A, UnitKind::Builder, 8);
        spawn(w, C, UnitKind::Warrior, 15);
        let first = spawn(w, C, UnitKind::Warrior, 9);
        spawn(w, C, UnitKind::Warrior, 7);
        (first, earlier, later)
    });
    let command = npc_order(&sim, &mut NpcDriver::new());
    assert_eq!(
        command,
        Command::Movement(MovementOrder::MoveUnit {
            unit: first,
            to: plot(8)
        })
    );
    sim.execute(C, command).unwrap();
    assert!(sim.state().units().get(earlier).is_none());
    assert!(sim.state().units().get(later).is_some());
}

#[path = "camps.rs"]
mod camps;

#[test]
fn defensive_fire_respects_the_visible_naval_defender_over_a_wounded_embarked_passenger() {
    let (mut sim, (city, passenger, escort)) = scenario(MINOR, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let city = found(w, C, 10);
        w.set_city_outer_max_hp(city, 100);
        w.set_city_strikes(city, 1);
        w.set_city_outer_hp(city, 100);
        w.set_war(C, A, true);
        w.set_terrain(plot(9), Terrain::Coast, false);
        let passenger = spawn(w, A, UnitKind::Warrior, 9);
        w.set_unit_hp(passenger, 1);
        w.set_unit_embarked(passenger, true);
        let escort = spawn(w, A, UnitKind::Galley, 9);
        w.set_active_player(C);
        (city, passenger, escort)
    });
    let cmd = ready(&mut sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Combat(CombatOrder::Strike(StrikeSite::City(city), escort))
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(sim.state().units().get(passenger).unwrap().hp, 1);
}

#[test]
fn civilian_capture_beyond_one_step_uses_the_attack_enabled_destination() {
    let (mut sim, (unit, victim)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        (
            spawn(w, C, UnitKind::Warrior, 10),
            spawn(w, A, UnitKind::Builder, 8),
        )
    });
    let cmd = npc_order(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::AttackMove {
            unit,
            destination: plot(8)
        })
    );
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().units().get(victim).is_none());
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(8));
}

#[path = "pursuit.rs"]
mod pursuit;
