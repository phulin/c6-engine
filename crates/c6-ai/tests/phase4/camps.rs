use super::*;
use c6_sim::MovementOrder;

#[test]
fn unit_dispersal_scales_only_for_human_major_players() {
    use c6_rules::Difficulty::*;
    for (human, gold) in [
        (None, 50),
        (Some(Settler), 65),
        (Some(Chieftain), 60),
        (Some(Warlord), 55),
        (Some(Prince), 50),
        (Some(King), 45),
        (Some(Emperor), 40),
        (Some(Immortal), 35),
        (Some(Deity), 30),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.player_mut(A).unwrap().set_human_difficulty(human);
            w.place_camp(plot(7), 1);
            spawn(w, A, stock_rules().1.warrior, 6)
        });
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(7) }),
        )
        .unwrap();
        assert_eq!(
            sim.state().players().get(A).unwrap().gold,
            gold * 100,
            "{human:?}"
        );
    }
}

#[test]
fn annexing_a_camp_grants_gold_and_faith_without_unit_rewards() {
    let (r, ids) = stock_rules();
    let (sim, guard) = scenario(&[PlayerKind::Major; 2], |w| {
        let rites = r
            .beliefs
            .iter()
            .find(|b| b.key == "initiation_rites")
            .unwrap()
            .id;
        w.claim_pantheon(A, rites);
        let guard = spawn(w, A, ids.warrior, 2);
        w.edit_unit(guard, |u| u.hp = 21);
        w.place_camp(plot(3), 1);
        found(w, A, 2);
        found(w, B, 18);
        guard
    });
    let p = sim.state().players().get(A).unwrap();
    assert!(!sim.state().board().has_camp(plot(3)));
    assert_eq!((p.gold, p.faith, p.ages.era_score), (5000, 5000, 0));
    assert!(!p.civic_boosts.contains(ids.c_military_tradition.index()));
    assert_eq!(sim.state().units().get(guard).unwrap().hp, 21);
}

#[test]
fn trader_and_religious_class_pass_through_without_activating_sites() {
    let (r, _) = stock_rules();
    for key in [
        "trader",
        "missionary",
        "apostle",
        "guru",
        "inquisitor",
        "great_prophet",
        "builder",
    ] {
        let eligible = matches!(key, "great_prophet" | "builder");
        let kind = r.units.iter().find(|u| u.key == key).unwrap().kind;
        for camp in [true, false] {
            let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
                found(w, A, 2);
                found(w, B, 18);
                if camp {
                    w.place_camp(plot(7), 1);
                } else {
                    w.place_village(plot(7));
                }
                spawn(w, A, kind, 6)
            });
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit { unit, to: plot(7) }),
            )
            .unwrap();
            let board = sim.state().board();
            assert_eq!(
                board.has_camp(plot(7)) || board.has_village(plot(7)),
                !eligible,
                "{key} camp={camp}"
            );
        }
    }
}

#[test]
fn a_legacy_trader_escort_can_still_clear_a_camp_through_its_guard() {
    let ids = stock_rules().1;
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.place_camp(plot(7), 1);
        (spawn(w, A, ids.warrior, 6), spawn(w, A, ids.trader, 6))
    });
    // EnterFormation excludes Traders. Older snapshots could already contain this pair.
    assert!(
        sim.execute(
            A,
            Command::Movement(MovementOrder::Escort { guard, charge })
        )
        .is_err()
    );
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .link_escort(guard, charge);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: charge,
            to: plot(7),
        }),
    )
    .unwrap();
    let state = sim.state();
    assert!(!state.board().has_camp(plot(7)));
    assert_eq!(state.units().get(guard).unwrap().plot, plot(7));
    assert_eq!(state.players().get(A).unwrap().gold, 5000);
}
