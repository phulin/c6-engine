use super::*;
use c6_sim::diplomacy;

fn favor(s: &GameState, player: PlayerId) -> i32 {
    s.players().get(player).unwrap().diplomatic_favor
}

#[test]
fn favor_charges_the_net_major_balance_and_keeps_the_capital_charge_after_defeat() {
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let (r, ids) = stock_rules();
    for id in [A, B, C] {
        let settler = w
            .state()
            .units()
            .iter()
            .find_map(|(u, unit)| (unit.owner == id && unit.kind == ids.settler).then_some(u))
            .unwrap();
        let plot = lifecycle::can_found_city(r, w.state(), id, settler).unwrap();
        lifecycle::apply_found_city(r, ids, &mut w, id, settler, plot, String::new());
    }
    w.player_mut(A).unwrap().set_diplomatic_favor(30);
    w.add_grievances(A, C, 800);
    w.add_grievances(A, B, 300);
    w.add_grievances(B, A, 51);
    for (added, expected) in [(0, 30), (1, 29), (500, 19)] {
        w.add_grievances(A, B, added);
        diplomacy::settle_influence(&mut w, A);
        assert_eq!(favor(w.state(), A), expected);
    }
    diplomacy::settle_influence(&mut w, B);
    assert_eq!(favor(w.state(), B), 0);

    // Taking Mohenjo-Daro does not count as taking a major capital.
    for (id, expected) in [(C, 9), (B, 4)] {
        let city = w.state().players().get(id).unwrap().capital;
        w.transfer_city(city, A);
        lifecycle::reconcile_defeats(r, &mut w);
        assert!(!w.state().players().get(id).unwrap().alive);
        diplomacy::settle_influence(&mut w, A);
        assert_eq!(favor(w.state(), A), expected);
    }
    diplomacy::settle_influence(&mut w, A);
    assert_eq!(favor(w.state(), A), 0);
}

fn votes(target: Target, support: bool, votes: u8) -> Command {
    Command::Vote(Vote {
        choice: Resolution { target, support },
        votes,
    })
}

#[test]
fn energy_tie_uses_building_order_and_victory_tie_uses_committed_favor_before_refunds() {
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_world_era(Era::Modern);
    w.set_turn(331);
    w.edit_congress(|c| {
        c.next_session = 361;
        c.agenda = vec![
            Issue::GlobalEnergyTreaty,
            Issue::PublicRelations,
            Issue::DiplomaticVictory,
        ];
    });
    let r = stock_rules().0;
    assert_eq!(
        congress::choices(r, w.state(), A, Issue::DiplomaticVictory),
        [Target::Player(A)]
    );
    w.set_met(A, B);
    assert_eq!(
        congress::choices(r, w.state(), B, Issue::DiplomaticVictory),
        [Target::Player(A), Target::Player(B)]
    );
    assert!(congress::choices(r, w.state(), C, Issue::DiplomaticVictory).is_empty());
    let plants = congress::choices(r, w.state(), A, Issue::GlobalEnergyTreaty);
    let indexes: Vec<_> = plants
        .iter()
        .map(|t| match t {
            Target::PowerPlant(b) => r.building(*b).collection_index,
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(indexes, [34, 116, 117]);
    w.player_mut(A).unwrap().set_diplomatic_favor(55);
    w.player_mut(B).unwrap().set_diplomatic_favor(30);
    let mut sim = restore(&s);
    sim.execute(A, ballot(plants[1], false)).unwrap();
    sim.execute(A, votes(Target::Grievances(A), true, 3))
        .unwrap();
    let before = sim.snapshot();
    for invalid in [ballot(plants[0], true), votes(Target::Player(A), true, 3)] {
        assert!(sim.execute(A, invalid).is_err());
        assert_eq!(&before, sim.state());
    }
    sim.execute(A, votes(Target::Player(A), true, 2)).unwrap();
    let mut sim = restore(sim.state());
    sim.execute(B, ballot(plants[0], false)).unwrap();
    sim.execute(B, votes(Target::Grievances(B), false, 2))
        .unwrap();
    sim.execute(B, votes(Target::Player(B), true, 2)).unwrap();

    // Qin spends 10 of 20 versus Trajan's 10 of 25. Refunding Qin's
    // opposing Public Relations ballot first would reverse the result.
    let c = sim.state().congress();
    assert_eq!(c.outcome(plants[0]), Some(false));
    assert_eq!(c.outcome(Target::Grievances(A)), Some(true));
    assert_eq!(c.outcome(Target::Player(B)), Some(true));
    assert_eq!([points(&sim, A), points(&sim, B)], [1, 4]);
    assert_eq!([favor(sim.state(), A), favor(sim.state(), B)], [20, 20]);
}

#[test]
fn sovereignty_suspends_only_the_unique_bonus_through_the_next_vote() {
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_world_era(Era::Medieval);
    w.set_turn(121);
    w.set_met(A, C);
    w.add_envoys(A, C, 3);
    let minor = CityState::MohenjoDaro;
    assert!(w.state().has_city_state_bonus(A, minor));
    w.edit_congress(|c| {
        c.next_session = 151;
        c.agenda = vec![Issue::Sovereignty, Issue::TradeTreaty];
    });
    let categories = congress::choices(stock_rules().0, w.state(), A, Issue::Sovereignty);
    assert_eq!(categories.len(), 6);
    let mut sim = restore(&s);
    for actor in [A, B] {
        sim.execute(actor, ballot(Target::CityStates(minor.category()), false))
            .unwrap();
        sim.execute(actor, ballot(Target::Trade(actor), true))
            .unwrap();
    }
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    assert_eq!(w.state().suzerain(C), Some(A));
    assert!(!w.state().has_city_state_bonus(A, minor));
    diplomacy::settle_influence(&mut w, A);
    assert_eq!(favor(w.state(), A), 1);
    w.set_turn(150);
    congress::advance(&mut w, &mut vec![]);
    assert!(w.state().congress().agenda.is_empty());
    w.set_turn(151);
    congress::advance(&mut w, &mut vec![]);
    let agenda = w.state().congress().agenda.clone();
    assert_eq!(agenda.len(), 2);
    assert!(!matches!(
        agenda[0],
        Issue::Sovereignty | Issue::TradeTreaty
    ));
    let mut sim = restore(&s);
    for actor in [A, B] {
        for issue in &agenda {
            assert!(!sim.state().has_city_state_bonus(A, minor));
            let target = congress::choices(sim.rules(), sim.state(), actor, *issue)[0];
            sim.execute(actor, ballot(target, true)).unwrap();
        }
    }
    assert!(sim.state().has_city_state_bonus(A, minor));
}
