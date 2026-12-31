use super::*;

#[test]
fn policy_filters_and_influence_follow_government_age_and_civic_unlocks() {
    use c6_rules::{Age, Era};
    use c6_sim::{diplomacy, progression};
    let r = stock_rules();
    assert_eq!((r.governments.len(), r.policies.len()), (13, 145));
    let card = |key: &str| r.policies.iter().find(|p| p.key == key).unwrap().kind;
    let civic = |key: &str| r.civics.iter().find(|c| c.key == key).unwrap().kind;
    let gov = |key: &str| r.governments.iter().find(|g| g.key == key).unwrap().kind;
    let leader = card("charismatic_leader");
    let monasticism = card("monasticism");
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        spawn(w, B, UnitKind::Settler, 20);
        w.set_world_era(Era::Classical);
        w.set_age(A, Age::Dark);
        w.set_government(A, gov("monarchy"));
        w.set_influence_points(A, 14_500);
        w.grant_civic(A, CivicKind::PoliticalPhilosophy);
        w.grant_civic(A, civic("suffrage"));
        w.set_active_policies(A, vec![leader, monasticism]);
        w.set_current_civic(A, Some(civic("ideology")));
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let options = view.available_policies();
    assert!(options.contains(&leader) && options.contains(&monasticism));
    assert!(!options.contains(&PolicyKind::OligarchicLegacy));
    assert!(!options.contains(&card("new_deal")));
    for def in &r.policies {
        let cmd = Command::Progression(ProgressionOrder::SetPolicies {
            policies: vec![def.kind],
        });
        assert_eq!(
            sim.validate(A, &cmd).is_ok(),
            options.contains(&def.kind),
            "{}",
            def.key
        );
    }
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    diplomacy::settle_influence(&mut w, A);
    let p = w.state().players().get(A).unwrap();
    assert_eq!(
        (p.envoys_available, p.influence_points, p.diplomatic_favor),
        // Monarchy applies its +50% after Charismatic Leader.
        (2, 550, 2)
    );
    assert_eq!(
        progression::credit_culture(&mut w, A, 1_000_000),
        Some(civic("ideology"))
    );
    // The civic marks the card obsolete. The next culture phase removes it.
    assert_eq!(
        w.state().players().get(A).unwrap().active_policies,
        [leader, monasticism]
    );
    w.set_active_player(B);
    let mut resumed = Simulator::from_snapshot(state);
    resumed.execute(B, Command::EndTurn).unwrap();
    let p = resumed.state().players().get(A).unwrap();
    assert_eq!(p.active_policies, [monasticism]);
    assert!(!progression::policy_available(
        p,
        Era::Renaissance,
        r.policy(monasticism)
    ));
    // ObsoletePolicies is a sweep, not a permanent ban on slotting.
    assert!(progression::policy_available(
        p,
        Era::Classical,
        r.policy(leader)
    ));
    resumed
        .execute(
            A,
            Command::Progression(ProgressionOrder::EditPolicySlots {
                clear: vec![],
                add: vec![c6_sim::state::PolicyPlacement {
                    position: c6_sim::state::PolicyPosition {
                        slot: c6_rules::PolicySlotKind::Diplomatic,
                        index: 0,
                    },
                    policy: leader,
                }],
            }),
        )
        .unwrap();
    assert!(
        resumed
            .state()
            .players()
            .get(A)
            .unwrap()
            .active_policies
            .contains(&leader)
    );
}

#[test]
fn government_plaza_legacy_needs_the_building_and_a_change_of_government() {
    use c6_sim::state::ProductionItem;
    let r = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 20);
        w.set_policy_unlocked_this_turn(A, true);
        w.grant_civic(A, CivicKind::PoliticalPhilosophy);
        w.set_government(A, GovernmentKind::Oligarchy);
        let plaza = r
            .buildings
            .iter()
            .find(|b| b.key == "gov_tall")
            .unwrap()
            .kind;
        economy::complete_item(w, home, ProductionItem::Building(plaza));
    });
    let policy = Command::Progression(ProgressionOrder::SetPolicies {
        policies: vec![PolicyKind::OligarchicLegacy],
    });
    assert!(sim.validate(A, &policy).is_err());
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::SetGovernment {
            government: GovernmentKind::ClassicalRepublic,
        }),
    )
    .unwrap();
    sim.execute(A, policy).unwrap();
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .has_policy(PolicyKind::OligarchicLegacy)
    );
}
