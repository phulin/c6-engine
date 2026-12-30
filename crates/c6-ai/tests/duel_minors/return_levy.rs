//! Command, provider activation and NPC checkpoints on the seed-one Duel.
use super::*;
use c6_ai::NpcDriver;
use c6_core::UnitKind;

const HIRE: Command = Command::Diplomacy(DiplomacyOrder::Levy {
    city_state: ZANZIBAR,
});
const RETURN: Command = Command::Diplomacy(DiplomacyOrder::ReturnLevy {
    city_state: ZANZIBAR,
});

fn contract() -> Simulator {
    let sim = opening();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_envoys(QIN, ZANZIBAR, 2);
    w.player_mut(QIN).unwrap().set_gold(16_001);
    assign(&mut w, QIN, AYUTTHAYA, Quest::TrainUnit(UnitKind::Warrior));
    let mut sim = restore(&s);
    assert!(c6_sim::diplomacy::levy::prepare(sim.rules(), sim.state(), QIN, ZANZIBAR).is_ok());
    assert_eq!(
        c6_sim::diplomacy::levy::cost(sim.rules(), sim.state(), QIN, ZANZIBAR),
        Some(8_000)
    );
    assert!(!c6_sim::diplomacy::levy::contract(sim.state(), QIN, ZANZIBAR).is_some());
    assert!(sim.validate(QIN, &RETURN).is_ok());
    replay(&mut sim, HIRE);
    let v = view(&sim, QIN);
    assert!(c6_sim::diplomacy::levy::contract(sim.state(), QIN, ZANZIBAR).is_some());
    assert!(!c6_sim::diplomacy::levy::prepare(sim.rules(), sim.state(), QIN, ZANZIBAR).is_ok());
    assert_eq!(
        c6_sim::diplomacy::levy::contract(sim.state(), QIN, ZANZIBAR)
            .map(|l| l.expires.saturating_sub(sim.state().turn())
                + u32::from(sim.state().active_player().index() < ZANZIBAR.index())),
        Some(30)
    );
    assert_eq!(
        v.has_met(AYUTTHAYA)
            .then(|| sim.world().quest(QIN, AYUTTHAYA))
            .flatten(),
        None
    );
    assert_eq!(
        v.has_met(AYUTTHAYA)
            .then(|| sim.state().effective_envoys(QIN, AYUTTHAYA)),
        Some(1)
    );
    assert_eq!(v.player().gold, 8_001);
    assert_eq!(
        c6_sim::diplomacy::levy::contract(sim.state(), ROME, ZANZIBAR)
            .map(|l| l.expires.saturating_sub(sim.state().turn())
                + u32::from(sim.state().active_player().index() < ZANZIBAR.index())),
        None
    );
    assert!(!c6_sim::diplomacy::levy::contract(sim.state(), ROME, ZANZIBAR).is_some());
    sim
}

#[test]
fn early_return_and_rehire_charge_twice_and_pay_one_training_quest() {
    let mut sim = contract();
    for gold in [8_001, 1] {
        let army = sim.state().diplomacy().levies()[0].units.clone();
        let score = view(&sim, QIN).player().ages.era_score;
        replay(&mut sim, RETURN);
        let v = view(&sim, QIN);
        assert_eq!(
            c6_sim::diplomacy::levy::contract(sim.state(), QIN, ZANZIBAR)
                .map(|l| l.expires.saturating_sub(sim.state().turn())
                    + u32::from(sim.state().active_player().index() < ZANZIBAR.index())),
            None
        );
        assert_eq!(v.player().ages.era_score, score);
        assert_eq!(v.player().gold, gold);
        assert_eq!(
            v.has_met(AYUTTHAYA)
                .then(|| sim.state().effective_envoys(QIN, AYUTTHAYA)),
            Some(1)
        );
        assert_eq!(
            v.has_met(ZANZIBAR)
                .then(|| sim.state().effective_envoys(QIN, ZANZIBAR)),
            Some(3)
        );
        assert_eq!(
            c6_sim::diplomacy::levy::cost(sim.rules(), sim.state(), QIN, ZANZIBAR),
            Some(8_000)
        );
        assert_eq!(
            c6_sim::diplomacy::levy::prepare(sim.rules(), sim.state(), QIN, ZANZIBAR).is_ok(),
            gold > 8_000
        );
        assert_eq!(
            sim.validate(QIN, &HIRE).is_ok(),
            c6_sim::diplomacy::levy::prepare(sim.rules(), sim.state(), QIN, ZANZIBAR).is_ok()
        );
        assert!(army.iter().all(|&id| sim.state().units().get(id).is_none()));
        let saved = sim.snapshot();
        replay(&mut sim, RETURN);
        assert_eq!(sim.state(), &saved);
        if gold == 8_001 {
            replay(&mut sim, HIRE);
            assert_eq!(view(&sim, QIN).player().ages.era_score, score + 1);
        }
    }
}

#[test]
fn provider_ticks_the_counter_then_resumes_returned_troops_under_npc_control() {
    let mut sim = contract();
    until(&mut sim, AYUTTHAYA);
    assert_eq!(
        c6_sim::diplomacy::levy::contract(sim.state(), QIN, ZANZIBAR)
            .map(|l| l.expires.saturating_sub(sim.state().turn())
                + u32::from(sim.state().active_player().index() < ZANZIBAR.index())),
        Some(30)
    );
    replay(&mut sim, Command::EndTurn);
    assert_eq!(
        c6_sim::diplomacy::levy::contract(sim.state(), QIN, ZANZIBAR)
            .map(|l| l.expires.saturating_sub(sim.state().turn())
                + u32::from(sim.state().active_player().index() < ZANZIBAR.index())),
        Some(29)
    );
    until(&mut sim, QIN);
    assert_eq!(
        c6_sim::diplomacy::levy::contract(sim.state(), QIN, ZANZIBAR)
            .map(|l| l.expires.saturating_sub(sim.state().turn())
                + u32::from(sim.state().active_player().index() < ZANZIBAR.index())),
        Some(29)
    );
    replay(&mut sim, RETURN);
    let troops: Vec<_> = view(&sim, ZANZIBAR)
        .owned_units()
        .filter(|(_, u)| u.kind == UnitKind::Warrior)
        .map(|(id, u)| {
            assert!(u.movement.is_zero() && u.acted_this_turn);
            id
        })
        .collect();
    assert_eq!(troops.len(), 2);
    until(&mut sim, ZANZIBAR);
    for id in troops {
        let u = sim.state().units().get(id).unwrap();
        assert!(!u.movement.is_zero() && !u.acted_this_turn);
    }
    let mut ai = NpcDriver::new();
    let mut rng = sim.state().rng().policy;
    for n in 0..32 {
        let bytes = bincode::serialize(&(sim.state(), ai.state(), rng)).unwrap();
        let (s, seat, mut other_rng): (GameState, _, _) = bincode::deserialize(&bytes).unwrap();
        let mut restored = NpcDriver::from_state(seat);
        let mut copy = restore(&s);
        let cmd = ai.choose_command(&view(&sim, ZANZIBAR), &mut rng);
        assert_eq!(
            cmd,
            restored.choose_command(&view(&copy, ZANZIBAR), &mut other_rng)
        );
        assert_eq!(rng, other_rng);
        assert_eq!(ai.state(), restored.state());
        assert_eq!(
            sim.execute(ZANZIBAR, cmd.clone()).unwrap(),
            copy.execute(ZANZIBAR, cmd.clone()).unwrap()
        );
        assert_eq!(sim.state(), copy.state());
        if cmd == Command::EndTurn {
            assert!(n > 0);
            assert_ne!(sim.state().active_player(), ZANZIBAR);
            return;
        }
    }
    panic!("provider activation did not finish");
}
