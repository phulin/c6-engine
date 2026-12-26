use super::npc_order;
use crate::*;
use PlayerKind::*;
use c6_ai::NpcDriver;
use c6_rules::MilitaryFormation;

fn tactical(sim: &mut Simulator, ai: &mut NpcDriver) -> Command {
    for _ in 0..16 {
        let cmd = npc_order(sim, ai);
        if !matches!(cmd, Command::Progression(_) | Command::City(_)) {
            return cmd;
        }
        sim.execute(C, cmd).unwrap();
    }
    panic!("outstanding research or production command");
}

#[test]
fn fortify_and_skip_preserve_activity_and_only_resting_guards_heal() {
    for acted in [false, true] {
        for skip in [false, true] {
            let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
                found(w, A, 1);
                found(w, B, 21);
                found(w, C, 10);
                w.set_active_player(C);
                let uid = spawn(w, C, stock_rules().1.warrior, 10);
                w.edit_unit(uid, |u| {
                    u.hp = 60;
                    u.acted_this_turn = acted
                });
                uid
            });
            let mut ai = NpcDriver::new();
            let cmd = tactical(&mut sim, &mut ai);
            assert_eq!(cmd, Command::Movement(MovementOrder::FortifyUnit { unit }));
            sim.execute(
                C,
                if skip {
                    Command::Movement(MovementOrder::SkipUnit { unit })
                } else {
                    cmd
                },
            )
            .unwrap();
            assert_eq!(
                sim.state().units().get(unit).unwrap().acted_this_turn,
                acted
            );
            sim.execute(C, Command::EndTurn).unwrap();
            assert_eq!(sim.state().units().get(unit).unwrap().hp > 60, !acted);
        }
    }
}

#[test]
fn overlapping_archer_reach_contributes_once_and_defensible_home_is_safe() {
    let (rules, ids) = stock_rules();
    let (sim, _) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(A, C, true);
        spawn(w, A, ids.archer, 8);
        spawn(w, A, ids.warrior, 2);
    });
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = view.spatial_queries();
    let mut values = q.observed_influence();
    assert_eq!(
        values[plot(9).index()],
        rules.unit(ids.archer).ranged as u16
    );
    assert_eq!(values[plot(10).index()], 0);
    assert_eq!(values[plot(2).index()], 0);
    let expected = values.clone();
    q.observed_influence_into(&mut values);
    assert_eq!(values, expected);
}

#[test]
fn support_before_promotion_and_formation_after_promotion() {
    let (r, ids) = stock_rules();
    let (mut sim, (guard, charge)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        let guard = spawn(w, C, ids.warrior, 10);
        w.edit_unit(guard, |u| u.xp = 15);
        spawn(w, C, ids.warrior, 11);
        let unlock = r
            .civics
            .iter()
            .find(|c| c.unlocks_formation == Some(MilitaryFormation::Corps))
            .unwrap()
            .kind;
        w.player_mut(C).unwrap().insert_civic(unlock);
        (guard, spawn(w, C, ids.battering_ram, 10))
    });
    let mut ai = NpcDriver::new();
    let cmd = tactical(&mut sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::Escort { guard, charge })
    );
    sim.execute(C, cmd).unwrap();
    let cmd = tactical(&mut sim, &mut ai);
    assert!(
        matches!(cmd,Command::Unit(UnitOrder::PromoteUnit{unit,..}) if unit==guard),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn merge_unlocked_singles_and_wander_only_with_idle_reserves() {
    let (r, ids) = stock_rules();
    for merge in [true, false] {
        let (mut sim, (guard, reserve)) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 21);
            found(w, C, 10);
            w.set_active_player(C);
            if merge {
                let unlock = r
                    .civics
                    .iter()
                    .find(|c| c.unlocks_formation == Some(MilitaryFormation::Corps))
                    .unwrap()
                    .kind;
                w.player_mut(C).unwrap().insert_civic(unlock);
            }
            (spawn(w, C, ids.warrior, 10), spawn(w, C, ids.warrior, 11))
        });
        let mut ai = NpcDriver::new();
        let cmd = tactical(&mut sim, &mut ai);
        if merge {
            assert_eq!(
                cmd,
                Command::Unit(UnitOrder::MergeUnits {
                    primary: guard,
                    reinforcement: reserve
                })
            );
        } else {
            assert!(
                matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}|MovementOrder::MoveVia{unit,..}) if unit==reserve),
                "{cmd:?}"
            );
        }
        sim.execute(C, cmd).unwrap();
        assert_eq!(sim.state().units().get(guard).unwrap().plot, plot(10));
    }
}

#[test]
fn independent_cities_mobilize_separate_rosters_against_their_own_attackers() {
    let (mut sim, armies) = scenario(&[Major, Major, FreeCities], |w| {
        found(w, A, 1);
        found(w, B, 22);
        w.set_active_player(C);
        [(7, A), (15, B)].map(|(x, attacker)| {
            let city = found(w, C, x);
            let roster = vec![
                spawn(w, C, stock_rules().1.warrior, x - 1),
                spawn(w, C, stock_rules().1.warrior, x + 1),
            ];
            let f = c6_state::entities::FreeCity {
                roster: roster.clone(),
                ..Default::default()
            };
            w.edit_city(city, |c| c.identity.independent = Some(Box::new(f)));
            w.record_aggressor(plot(x), attacker);
            (city, roster, attacker)
        })
    });
    let mut ai = NpcDriver::new();
    for (city, units, attacker) in armies {
        let cmd = tactical(&mut sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity { city, units })
        );
        sim.execute(C, cmd).unwrap();
        let raid = sim
            .state()
            .cities()
            .get(city)
            .unwrap()
            .identity
            .independent
            .as_ref()
            .unwrap()
            .retaliation
            .as_ref()
            .unwrap();
        assert_eq!(raid.attacker, attacker);
        ai = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
        );
    }
}
