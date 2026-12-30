use super::*;
use c6_core::TechKind;
use c6_rules::Leader;
use c6_sim::{MatchConfig, MovementOrder};

fn opening() -> (Simulator, PlayerId) {
    let mut s = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .with_runtime_verification(true);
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
    assert_eq!(p.research_reports.len(), 3);
    let mut known = BitMask128::EMPTY;
    for (report, tech) in p.research_reports.iter().zip([
        TechKind::Sailing,
        TechKind::BronzeWorking,
        TechKind::Shipbuilding,
    ]) {
        known.insert(tech.index());
        assert_eq!(report.known, known);
    }
    assert!(s.state().camps().is_empty());
    let saved = bincode::serialize(s.state()).unwrap();
    let mut restored = Simulator::from_snapshot(bincode::deserialize(&saved).unwrap())
        .with_runtime_verification(true);
    let decision =
        NpcDriver::new().decide_from_view(&PlayerView::from_simulator(&s, actor).unwrap());
    assert_eq!(decision.draws(), &[(5, 0), (6, 4), (5, 1)]);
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
    assert_eq!(s.state().rng().gameplay.call_count(), 925);
    assert_eq!(s.state().camps().len(), 1);
    let p = s.state().players().get(actor).unwrap();
    assert_eq!(p.current_tech, Some(TechKind::AnimalHusbandry));
    assert!(p.research_reports.is_empty());
    assert!(s.execute_decision(actor, decision).is_err());
}

#[test]
fn barbarian_activation_waits_for_research_or_end_turn() {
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
    let pending = c6_sim::CommandError::PendingObligation(c6_sim::Obligation::ChooseTech);
    assert_eq!(s.validate(actor, &command), Err(pending.clone()));
    assert_eq!(s.execute(actor, command), Err(pending));
    assert_eq!(before, bincode::serialize(s.state()).unwrap());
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
