use super::*;
use c6_sim::{ResearchMode, ResearchSelection};
use c6_core::TechKind;
use c6_rules::Leader;
use c6_sim::MovementOrder;

fn opening() -> (Simulator, PlayerId) {
    let mut s = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    loop {
        let actor = s.state().active_player();
        if s.state().players().get(actor).unwrap().kind == PlayerKind::Barbarian {
            return (s, actor);
        }
        s.execute(actor, Command::ForceEndTurn).unwrap();
    }
}

#[test]
fn each_grant_uses_the_tree_at_its_callback_before_camps() {
    let (mut s, actor) = opening();
    let p = s.state().players().get(actor).unwrap();
    for tech in [
        TechKind::Sailing,
        TechKind::BronzeWorking,
        TechKind::Shipbuilding,
    ] {
        assert!(p.has_tech(tech));
    }
    assert_eq!(p.current_tech, Some(TechKind::AnimalHusbandry));
    assert_eq!(s.state().rng().gameplay.call_count(), 925);
    assert_eq!(s.state().camps().len(), 1);
    let saved = bincode::serialize(s.state()).unwrap();
    let mut restored = Simulator::from_snapshot(bincode::deserialize(&saved).unwrap());
    let decision = NpcDriver::new().decide(&s);
    s.validate_decision(actor, &decision).unwrap();
    assert_eq!(saved, bincode::serialize(s.state()).unwrap());
    let events = s.execute_decision(actor, decision.clone()).unwrap();
    assert_eq!(
        events,
        restored.execute_decision(actor, decision.clone()).unwrap()
    );
    assert_eq!(
        bincode::serialize(s.state()).unwrap(),
        bincode::serialize(restored.state()).unwrap()
    );
    assert!(s.execute_decision(actor, decision).is_err());
}

#[test]
fn barbarian_activation_completes_before_orders() {
    let (mut s, actor) = opening();
    let before = bincode::serialize(s.state()).unwrap();
    let invalid = Command::Movement(MovementOrder::SkipUnit { unit: UnitId::NONE });
    assert!(s.validate(actor, &invalid).is_err());
    assert!(s.execute(actor, invalid).is_err());
    assert_eq!(before, bincode::serialize(s.state()).unwrap());
    let mut direct = Simulator::from_snapshot(s.snapshot());
    direct.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(direct.state().camps().len(), 1);
    let command = Command::Progression(ProgressionOrder::QueueCivic {
        selection: ResearchSelection::Path(Vec::new()),
        mode: ResearchMode::Exclusive,
    });
    s.execute(actor, command).unwrap();
    let command = Command::Progression(ProgressionOrder::QueueTech {
        selection: ResearchSelection::Path(Vec::new()),
        mode: ResearchMode::Exclusive,
    });
    s.validate(actor, &command).unwrap();
    s.execute(actor, command).unwrap();
    assert_eq!(s.state().camps().len(), 1);
    s.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(s.state().rng().gameplay, direct.state().rng().gameplay);
}
