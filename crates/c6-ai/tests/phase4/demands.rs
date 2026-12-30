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
    Simulator::from_snapshot(state)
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
    assert!(c6_sim::diplomacy::deals::can_demand(sim.state(), A, B));
    assert!(
        !c6_sim::diplomacy::deals::can_demand(sim.state(), A, A)
            && !c6_sim::diplomacy::deals::can_demand(sim.state(), A, C)
    );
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
    assert!(!c6_sim::diplomacy::deals::can_demand(war.state(), A, B));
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
    assert!(!c6_sim::diplomacy::deals::can_demand(friends.state(), A, B));
    let mut friends = switch(&friends, A);
    reject(&mut friends, A, demand(recurring(2)));
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
    )
    .unwrap();
    assert!(c6_sim::diplomacy::deals::can_demand(sim.state(), A, B));
    sim.execute(A, demand(recurring(1))).unwrap();
    assert!(!c6_sim::diplomacy::deals::can_demand(sim.state(), B, A));
    let mut sim = switch(&sim, B);
    sim.execute(B, Command::Deal(Decline { from: A })).unwrap();
    assert_eq!(
        view(&sim, A)
            .has_met(B)
            .then(|| { sim.world().diplomacy().get(B, A).history.demands }),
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
    let tech = v.iter_available_techs().collect::<Vec<_>>()[0];
    let civic = v.iter_available_civics().collect::<Vec<_>>()[0];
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
        Command::City(CityOrder::Produce {
            append: false,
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
        assert!(
            sim.state()
                .diplomacy()
                .deals()
                .iter()
                .filter(|d| d.partner(id).is_some()
                    && !(d.active && sim.state().is_at_war(d.from, d.to)))
                .next()
                .unwrap()
                .terms
                .demand
        );
    }
    assert_eq!(sim.state().diplomacy().deals().iter().filter(|d|d.partner(C).is_some() && !(d.active && sim.state().is_at_war(d.from,d.to))).count(), 0);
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
        assert_eq!(
            view(s, A)
                .has_met(B)
                .then(|| { s.world().diplomacy().get(B, A).history.demands }),
            Some(expected)
        );
        assert_eq!(view(s, B).relation(A).unwrap().history.demands, expected);
        assert_eq!(
            view(s, A).relation(B).unwrap().history.demands,
            Default::default()
        );
        assert_eq!(
            view(s, C)
                .has_met(B)
                .then(|| { s.world().diplomacy().get(B, C).history.demands }),
            Some(Default::default())
        );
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
        {
            w.set_resource_stock(
                B,
                c6_core::ResourceKind::new((ResourceKind::Horses.index()) as u16),
                9,
            )
        };
        {
            w.add_free_luxury(B, ResourceKind::Silk, 2)
        };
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
    let mut stale = grant(&s, B, |w| w.set_free_luxuries(B, Vec::new()));
    reject(&mut stale, B, accept());
    let mut stale = grant(&s, B, |w| {
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                50,
            )
        }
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
    deals::settle(&mut w);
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
    let income = c6_sim::economy::treasury::tradable_income(sim.rules(), sim.state(), A) as u16;
    let received = c6_sim::economy::treasury::tradable_income(sim.rules(), sim.state(), B);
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
    assert_eq!(
        c6_sim::economy::treasury::tradable_income(sim.rules(), sim.state(), A),
        0
    );
    assert_eq!(
        c6_sim::economy::treasury::tradable_income(sim.rules(), sim.state(), B),
        received + u32::from(income)
    );
    let mut sim = switch(&sim, A);
    reject(&mut sim, A, proposal(1));
    reject(&mut sim, A, demand(recurring(u16::MAX)));
    let available = c6_sim::economy::treasury::tradable_income(sim.rules(), sim.state(), B) as u16;
    sim.execute(A, demand(recurring(available))).unwrap();
    let mut sim = grant(&sim, B, |w| {
        spawn(w, B, UnitKind::Swordsman, 11);
    });
    reject(&mut sim, B, accept());
    assert_eq!(
        view(&sim, A)
            .has_met(B)
            .then(|| { sim.world().diplomacy().get(B, A).history.demands }),
        Some(Default::default())
    );
}

#[test]
fn unilateral_ordinary_request_is_not_tribute_and_favor_cannot_be_swapped() {
    let (s, _) = partners();
    let mut s = grant(&s, A, |w| {
        for id in [A, B] {
            w.set_diplomatic_favor(id, 10);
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
        view(&s, A)
            .has_met(B)
            .then(|| { s.world().diplomacy().get(B, A).history.demands }),
        Some(Default::default())
    );
}
