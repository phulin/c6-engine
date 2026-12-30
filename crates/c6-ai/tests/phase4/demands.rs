use super::*;
use crate::pacts::reload;
use c6_core::{ResourceKind, UnitKind};
use c6_sim::state::diplomacy::DemandOpinion;

fn view(s: &Simulator, actor: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(s, actor).unwrap()
}
fn demand(request: Payment) -> Command {
    Command::Deal(Demand { to: B, request })
}
fn offer(t: Terms) -> Command {
    Command::Deal(Offer { to: B, terms: t })
}
fn accept() -> Command {
    Command::Deal(Accept { from: A })
}
fn grant(s: &Simulator, actor: PlayerId, edit: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(actor);
    edit(&mut w);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}
fn reject(sim: &mut Simulator, actor: PlayerId, cmd: Command) {
    let old = sim.snapshot();
    assert!(sim.execute(actor, cmd).is_err());
    assert_eq!(&old, sim.state());
}
fn recurring(amount: u16) -> Payment {
    Payment {
        gold_per_turn: amount,
        ..Default::default()
    }
}

#[test]
fn demand_restricts_terms_and_counterparties_but_not_denounced_partners() {
    let (mut sim, _) = partners();
    let me = view(&sim, A);
    assert!(me.can_demand(B));
    assert!(!me.can_demand(A) && !me.can_demand(C));
    for t in [
        Payment::default(),
        Payment {
            favor: 1,
            ..Default::default()
        },
        Payment {
            open_borders: true,
            ..Default::default()
        },
        Payment {
            resources: vec![(ResourceKind::Wheat, 1)],
            ..Default::default()
        },
    ] {
        reject(&mut sim, A, demand(t));
    }
    reject(
        &mut sim,
        A,
        offer(Terms {
            demand: true,
            request: recurring(1),
            give: recurring(1),
            ..Default::default()
        }),
    );
    let mut war = grant(&sim, A, |w| w.set_war(A, B, true));
    assert!(!view(&war, A).can_demand(B));
    reject(&mut war, A, demand(recurring(1)));
    let mut friends = switch(&sim, A);
    friends
        .execute(
            A,
            offer(Terms {
                friendship: true,
                ..Default::default()
            }),
        )
        .unwrap();
    let mut friends = switch(&friends, B);
    friends.execute(B, accept()).unwrap();
    assert!(!view(&friends, A).can_demand(B));
    let mut friends = switch(&friends, A);
    reject(&mut friends, A, demand(recurring(2)));
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
    )
    .unwrap();
    assert!(view(&sim, A).can_demand(B));
    sim.execute(A, demand(recurring(1))).unwrap();
    assert!(!view(&sim, B).can_demand(A));
    let mut sim = switch(&sim, B);
    sim.execute(B, Command::Deal(Decline { from: A })).unwrap();
    assert_eq!(
        view(&sim, A).demand_opinion_of_me(B),
        Some(Default::default())
    );
}

#[test]
fn one_time_tribute_stacks_and_restarts_recipient_recovery_after_reload() {
    let (s, _) = partners();
    let mut sim = grant(&s, A, |w| {
        w.set_met(A, C);
        w.set_met(B, C);
    });
    // A must be ready to end its turn to tick B's diplomatic opinion.
    let v = view(&sim, A);
    let tech = v.available_techs()[0];
    let civic = v.available_civics()[0];
    let city = v.player().capital;
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::ChooseTech { tech }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::ChooseCivic { civic }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::City(CityOrder::SetProduction {
            city,
            item: c6_sim::state::ProductionItem::Unit(UnitKind::Warrior),
        }),
    )
    .unwrap();
    let v = view(&sim, A);
    let policies = [
        c6_rules::PolicySlotKind::Military,
        c6_rules::PolicySlotKind::Economic,
    ]
    .map(|slot| {
        v.available_policies()
            .into_iter()
            .find(|&card| v.rules().policy(card).slot == slot)
            .unwrap()
    });
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::SetPolicies {
            policies: policies.into(),
        }),
    )
    .unwrap();
    let iron = ResourceKind::Iron;
    let ask = demand(Payment {
        resources: vec![(iron, 3)],
        ..Default::default()
    });
    let wire = bincode::serialize(&ask).unwrap();
    assert_eq!(bincode::deserialize::<Command>(&wire).unwrap(), ask);
    sim.execute(A, ask.clone()).unwrap();
    for id in [A, B] {
        assert!(view(&sim, id).iter_deals().next().unwrap().terms.demand);
    }
    assert_eq!(view(&sim, C).iter_deals().count(), 0);
    let mut outsider = switch(&sim, C);
    reject(&mut outsider, C, accept());
    let mut sim = reload(&sim, B, 2);
    sim.execute(B, accept()).unwrap();
    assert!(sim.state().diplomacy().deals().is_empty());
    assert_eq!(view(&sim, A).player().strategic_amount(iron), 3);
    assert_eq!(view(&sim, B).player().strategic_amount(iron), 17);
    let check = |s: &Simulator, value, turns_since_change| {
        let expected = DemandOpinion {
            value,
            turns_since_change,
        };
        assert_eq!(view(s, A).demand_opinion_of_me(B), Some(expected));
        assert_eq!(view(s, B).relation(A).unwrap().history.demands, expected);
        assert_eq!(
            view(s, A).relation(B).unwrap().history.demands,
            Default::default()
        );
        assert_eq!(view(s, C).demand_opinion_of_me(B), Some(Default::default()));
        assert_eq!(view(s, B).relation(A).unwrap().grievances, 0);
    };
    check(&sim, -5, 0);
    for t in 3..=8 {
        sim = reload(&sim, A, t);
        sim.execute(A, Command::EndTurn).unwrap();
        check(&sim, if t < 7 { -5 } else { -4 }, ((t - 2) % 5) as u8);
    }
    sim = reload(&sim, A, 9);
    sim.execute(A, ask).unwrap();
    sim = switch(&sim, B);
    sim.execute(B, accept()).unwrap();
    // Accumulates adds the previous value twice, then applies -5.
    check(&sim, -13, 0);
}

#[test]
fn mixed_tribute_checks_each_stock_then_keeps_only_recurring_resources() {
    let (s, _) = partners();
    let mut s = grant(&s, A, |w| {
        w.player_mut(B).unwrap().strategic_stock_mut()[ResourceKind::Horses.index()] = 9;
        w.player_mut(B)
            .unwrap()
            .free_luxuries_mut()
            .push((ResourceKind::Silk, 2));
        economy::reconcile_luxury_amenities(w);
    });
    for k in [ResourceKind::Horses, ResourceKind::Silk] {
        reject(
            &mut s,
            A,
            demand(Payment {
                resources: vec![(k, 1), (k, 1)],
                ..Default::default()
            }),
        );
    }
    s.execute(
        A,
        demand(Payment {
            resources: vec![
                (ResourceKind::Iron, 6),
                (ResourceKind::Silk, 2),
                (ResourceKind::Horses, 9),
            ],
            ..Default::default()
        }),
    )
    .unwrap();
    let mut stale = grant(&s, B, |w| {
        w.player_mut(B).unwrap().free_luxuries_mut().clear()
    });
    reject(&mut stale, B, accept());
    let mut stale = grant(&s, B, |w| {
        w.player_mut(A).unwrap().strategic_stock_mut()[ResourceKind::Iron.index()] = 50
    });
    reject(&mut stale, B, accept());
    let mut s = switch(&s, B);
    s.execute(B, accept()).unwrap();
    assert_eq!(view(&s, A).player().strategic_amount(ResourceKind::Iron), 6);
    assert_eq!(
        view(&s, A).player().strategic_amount(ResourceKind::Horses),
        9
    );
    assert_eq!(
        view(&s, B).player().strategic_amount(ResourceKind::Horses),
        0
    );
    assert_eq!(
        view(&s, B).player().strategic_amount(ResourceKind::Iron),
        14
    );
    assert_eq!(
        view(&s, A)
            .luxury_supply(ResourceKind::Silk)
            .unwrap()
            .imported,
        2
    );
    let d = &s.state().diplomacy().deals()[0];
    assert!(d.active && d.terms.demand);
    assert_eq!(d.terms.request.resources, [(ResourceKind::Silk, 2)]);
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(d.expires);
    deals::settle(&mut w, &mut Vec::new());
    let s = Simulator::from_snapshot(state);
    assert_eq!(
        view(&s, A)
            .luxury_supply(ResourceKind::Silk)
            .unwrap()
            .imported,
        0
    );
    assert_eq!(view(&s, A).player().strategic_amount(ResourceKind::Iron), 6);
}

#[test]
fn recurring_income_revalidates_after_upkeep_and_accounts_for_existing_deals() {
    let (mut sim, _) = partners();
    let income = view(&sim, A).tradable_gold_per_turn() as u16;
    let received = view(&sim, B).tradable_gold_per_turn();
    assert!(income > 0);
    let proposal = |n| {
        offer(Terms {
            give: recurring(n),
            ..Default::default()
        })
    };
    reject(&mut sim, A, proposal(income + 1));
    sim.execute(A, proposal(income)).unwrap();
    let mut stale = grant(&sim, B, |w| {
        spawn(w, A, UnitKind::Swordsman, 4);
    });
    reject(&mut stale, B, accept());
    let mut sim = switch(&sim, B);
    sim.execute(B, accept()).unwrap();
    assert_eq!(view(&sim, A).tradable_gold_per_turn(), 0);
    assert_eq!(
        view(&sim, B).tradable_gold_per_turn(),
        received + u32::from(income)
    );
    let mut sim = switch(&sim, A);
    reject(&mut sim, A, proposal(1));
    reject(&mut sim, A, demand(recurring(u16::MAX)));
    let available = view(&sim, B).tradable_gold_per_turn() as u16;
    sim.execute(A, demand(recurring(available))).unwrap();
    let mut sim = grant(&sim, B, |w| {
        spawn(w, B, UnitKind::Swordsman, 11);
    });
    reject(&mut sim, B, accept());
    assert_eq!(
        view(&sim, A).demand_opinion_of_me(B),
        Some(Default::default())
    );
}

#[test]
fn unilateral_ordinary_request_is_not_tribute_and_favor_cannot_be_swapped() {
    let (s, _) = partners();
    let mut s = grant(&s, A, |w| {
        for id in [A, B] {
            w.player_mut(id).unwrap().set_diplomatic_favor(10);
        }
    });
    let favor = Payment {
        favor: 3,
        ..Default::default()
    };
    reject(
        &mut s,
        A,
        offer(Terms {
            give: favor.clone(),
            request: favor.clone(),
            ..Default::default()
        }),
    );
    s.execute(
        A,
        offer(Terms {
            request: favor,
            ..Default::default()
        }),
    )
    .unwrap();
    let mut s = switch(&s, B);
    s.execute(B, accept()).unwrap();
    assert_eq!(view(&s, A).player().diplomatic_favor, 13);
    assert_eq!(
        view(&s, A).demand_opinion_of_me(B),
        Some(Default::default())
    );
}
