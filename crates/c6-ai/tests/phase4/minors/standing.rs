use super::{homeland_recruitment::replay, *};
use PlayerKind::*;
use c6_ai::{NpcDriver, npc::NpcOperation::*};
use c6_core::Rng;
use c6_rules::MilitaryFormation;

const PLAYERS: &[PlayerKind] = &[Major, Major, CityState];

fn defenders(ai: &NpcDriver) -> Vec<UnitId> {
    ai.state().seats[C.index()]
        .operations
        .iter()
        .flat_map(|op| match op {
            DefendHome { units, .. } => units.as_slice(),
            _ => panic!("unexpected station {op:?}"),
        })
        .copied()
        .collect()
}

#[test]
fn standing_army_keeps_equal_incumbents_and_replaces_the_first_weakest_only() {
    let i = stock_rules().1;
    let (sim, (city, first, second, reserve, archer)) = scenario(PLAYERS, |w| {
        found(w, A, 1);
        found(w, B, 22);
        let city = found(w, C, 10);
        w.edit_city(city, |c| c.population = 4);
        w.set_active_player(C);
        spawn(w, C, i.scout, 10);
        let [a, b, c] = [11, 12, 13].map(|x| spawn(w, C, i.warrior, x));
        (city, a, b, c, spawn(w, C, i.archer, 14))
    });
    let mut ai = NpcDriver::new();
    npc_order(&sim, &mut ai);
    assert_eq!(defenders(&ai), [first, second]);
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_turn(sim.state().turn() + 1);
    w.edit_city(city, |c| c.population = 1);
    w.edit_unit(reserve, |u| u.formation = MilitaryFormation::Corps);
    npc_order(&Simulator::from_snapshot(s.clone()), &mut ai);
    assert_eq!(defenders(&ai), [second, reserve]);
    let mut ai = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let mut w = s.world_mut(&mut log);
    w.set_turn(sim.state().turn() + 2);
    w.edit_unit(archer, |u| u.formation = MilitaryFormation::Army);
    npc_order(&Simulator::from_snapshot(s), &mut ai);
    assert_eq!(defenders(&ai), [reserve, archer]);
}

#[test]
fn last_waiting_defender_can_capture_only_with_field_recruitment() {
    let i = stock_rules().1;
    for support in [false, true] {
        let (mut sim, (last, builder)) = scenario(PLAYERS, |w| {
            found(w, A, 1);
            found(w, B, 22);
            let c = found(w, C, 11);
            w.edit_city(c, |c| c.population = 4);
            w.set_active_player(C);
            w.set_war(C, A, true);
            spawn(w, C, i.warrior, 7);
            let last = spawn(w, C, i.warrior, 9);
            if support {
                spawn(w, C, i.archer, 10);
            }
            (last, spawn(w, A, i.builder, 8))
        });
        let issued = replay(&mut sim, &mut NpcDriver::new(), C, Rng::from_seed(11));
        assert_eq!(
            issued.contains(&Command::Movement(MovementOrder::MoveUnit {
                unit: last,
                to: plot(8)
            })),
            support,
            "{issued:?}"
        );
        assert_eq!(sim.state().units().get(builder).is_none(), support);
    }
}

#[test]
fn field_attack_beyond_home_ring_follows_suzerain_and_stops_on_allegiance_change() {
    let i = stock_rules().1;
    for change in [false, true] {
        let (mut sim, (defender, archer, target, visitor)) = scenario(PLAYERS, |w| {
            found(w, A, 2);
            found(w, B, 22);
            found(w, C, 15);
            w.set_met(A, B);
            w.set_met(A, C);
            w.set_met(B, C);
            w.add_envoys(B, C, 3);
            w.add_envoys(A, C, 2);
            w.player_mut(A).unwrap().set_envoys_available(2);
            let visitor = spawn(w, A, i.builder, 14);
            let defender = spawn(w, C, i.warrior, 15);
            let archer = spawn(w, C, i.archer, 9);
            let target = spawn(w, A, i.warrior, 7);
            w.edit_unit(target, |u| u.hp = 1);
            (defender, archer, target, visitor)
        });
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
        )
        .unwrap();
        assert!(sim.state().is_at_war(A, C));
        assert_ne!(sim.state().units().get(visitor).unwrap().plot, plot(14));
        if change {
            for _ in 0..2 {
                sim.execute(
                    A,
                    Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: C }),
                )
                .unwrap();
            }
            assert!(sim.state().is_at_war(B, C));
            assert_eq!(sim.state().suzerain(C), Some(A));
        }
        assert_eq!(sim.state().is_at_war(A, C), !change);
        let mut s = sim.snapshot();
        s.world_mut(&mut DeltaLog::new()).set_active_player(C);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        let mut ai = NpcDriver::new();
        let issued = replay(&mut sim, &mut ai, C, Rng::from_seed(19));
        assert_eq!(defenders(&ai), [defender]);
        assert_eq!(
            issued.contains(&Command::Combat(CombatOrder::Attack {
                attacker: archer,
                mode: AttackMode::Ranged,
                plot: plot(7)
            })),
            !change,
            "{issued:?}"
        );
        assert_eq!(sim.state().units().get(target).is_none(), !change);
    }
}

#[test]
fn a_reachable_responder_releases_the_archer_even_without_a_profitable_attack() {
    let i = stock_rules().1;
    for responder in [false, true] {
        let (mut sim, (archer, target)) = scenario(PLAYERS, |w| {
            found(w, A, 1);
            found(w, B, 22);
            found(w, C, 15);
            w.set_active_player(C);
            w.set_war(C, A, true);
            let archer = spawn(w, C, i.archer, 9);
            if responder {
                let spent = spawn(w, C, i.slinger, 8);
                w.edit_unit(spent, |u| u.attacks_remaining = 0);
            }
            let target = spawn(w, A, i.warrior, 7);
            w.edit_unit(target, |u| u.hp = 1);
            (archer, target)
        });
        let mut ai = NpcDriver::new();
        let issued = replay(&mut sim, &mut ai, C, Rng::from_seed(11));
        assert_eq!(defenders(&ai), [archer]);
        assert_eq!(
            sim.state().units().get(target).is_none(),
            responder,
            "{issued:?}"
        );
        if !responder {
            assert!(
                issued.contains(&Command::Movement(MovementOrder::FortifyUnit {
                    unit: archer
                })),
                "{issued:?}"
            );
            assert!(
                issued.contains(&Command::Movement(MovementOrder::FinishMoves {
                    unit: archer
                })),
                "{issued:?}"
            );
        }
    }
}

#[test]
fn two_waiting_archers_release_only_the_second_at_the_same_anchor() {
    let i = stock_rules().1;
    let (mut sim, (first, last)) = scenario(PLAYERS, |w| {
        found(w, A, 1);
        found(w, B, 22);
        let city = found(w, C, 15);
        w.edit_city(city, |c| c.population = 4);
        w.set_active_player(C);
        w.set_war(C, A, true);
        let first = spawn(w, C, i.archer, 5);
        let last = spawn(w, C, i.archer, 9);
        let spent = spawn(w, C, i.slinger, 8);
        w.edit_unit(spent, |u| u.attacks_remaining = 0);
        spawn(w, A, i.warrior, 7);
        (first, last)
    });
    let mut ai = NpcDriver::new();
    let issued = replay(&mut sim, &mut ai, C, Rng::from_seed(11));
    assert_eq!(defenders(&ai), [first, last]);
    let attackers = issued
        .iter()
        .filter_map(|cmd| match cmd {
            Command::Combat(CombatOrder::Attack { attacker, .. }) => Some(*attacker),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(attackers, [last], "{issued:?}");
}
