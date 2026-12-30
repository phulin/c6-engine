//! Exercise the treasury through player activation, including the date sweep.
use super::*;
use c6_core::GovernmentKind;
use c6_core::{BuildingKind, DistrictKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{Leader, MilitaryFormation};
use c6_sim::state::{Anarchy, ProductionItem, ProductionOrder};

fn view(sim: &Simulator, id: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, id).unwrap()
}

fn setup(give: Payment, request: Payment) -> Simulator {
    let r = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        for (id, x, leader) in [(A, 3, Leader::Trajan), (B, 16, Leader::QinShiHuang)] {
            w.player_mut(id).unwrap().leader = Some(leader);
            let city = found(w, id, x);
            w.edit_city(city, |c| {
                c.queue.push(ProductionOrder {
                    item: ProductionItem::Unit(UnitKind::Warrior),
                    cost: 100_000,
                    progress: 0,
                    fraction: 0,
                })
            });
            let p = w.player_mut(id).unwrap();
            p.set_current_tech(Some(TechKind::Rocketry));
            p.set_current_civic(Some(r.civics.last().unwrap().kind));
            p.set_gold(10000);
        }
        w.set_met(A, B);
        w.player_mut(B)
            .unwrap()
            .free_luxuries
            .push((ResourceKind::Silk, 1));
        w.player_mut(B).unwrap().strategic_stock[ResourceKind::Iron.index()] = 10;
    });
    sim.execute(
        A,
        Command::Deal(Offer {
            to: B,
            terms: Terms {
                give,
                request,
                ..Default::default()
            },
        }),
    )
    .unwrap();
    let mut sim = switch(&sim, B);
    sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
    sim
}

fn recurring(amount: u16) -> Payment {
    Payment {
        gold_per_turn: amount,
        ..Default::default()
    }
}

fn edit(sim: &Simulator, change: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    change(&mut state.world_mut(&mut c6_sim::SimRuntime::setup()));
    Simulator::from_snapshot(state)
}

#[test]
fn taxes_are_independent_and_the_first_tax_on_the_end_date_precedes_expiry() {
    let sim = setup(
        Payment {
            gold: 12,
            ..Default::default()
        },
        Payment {
            resources: vec![(ResourceKind::Silk, 1), (ResourceKind::Iron, 4)],
            ..recurring(2)
        },
    );
    assert_eq!(view(&sim, A).player().gold, 8800);
    assert_eq!(view(&sim, B).player().gold, 11200);
    assert_eq!(
        view(&sim, A).player().strategic_amount(ResourceKind::Iron),
        4
    );
    let capital = view(&sim, A).player().capital;
    assert_eq!(
        sim.state().cities().get(capital).unwrap().luxury_amenities,
        1
    );
    let mut sim = edit(&sim, |w| w.set_turn(29));
    for actor in [B, A, B, A] {
        let next = if actor == B { A } else { B };
        let player = view(&sim, next);
        let expected = player.player().gold
            + c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), next).net();
        let unchanged = view(&sim, actor).player().gold;
        let mut restored = switch(&sim, actor);
        sim.execute(actor, Command::EndTurn).unwrap();
        restored.execute(actor, Command::EndTurn).unwrap();
        assert!(sim.state() == restored.state());
        assert_eq!(view(&sim, next).player().gold, expected);
        assert_eq!(view(&sim, actor).player().gold, unchanged);
        let expired = sim.state().turn() == 31;

        assert_eq!(
            view(&sim, A)
                .luxury_supply(ResourceKind::Silk)
                .unwrap()
                .imported,
            i32::from(!expired)
        );
        assert_eq!(
            sim.state().cities().get(capital).unwrap().luxury_amenities,
            i16::from(!expired)
        );
        assert_eq!(
            view(&sim, B).player().strategic_amount(ResourceKind::Iron),
            6
        );
    }
}

#[test]
fn equal_reciprocal_items_survive_and_anarchy_blocks_only_the_incoming_yield() {
    let sim = setup(recurring(2), recurring(2));
    assert_eq!(sim.state().diplomacy().deals().iter().filter(|d|d.partner(A).is_some() && !(d.active && sim.state().is_at_war(d.from,d.to))).count(), 1);
    let mut sim = edit(&sim, |w| {
        let p = w.player_mut(A).unwrap();
        p.set_gold(0);
        p.change_government(
            GovernmentKind::NONE,
            1,
            Some(Anarchy {
                government: GovernmentKind::Chiefdom,
                ends: 5,
                previous: vec![],
            }),
        );
    });
    let budget = c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), A);
    assert_eq!(
        (budget.income, budget.maintenance, budget.tradable()),
        (0, 200, 0)
    );
    let report = sim.execute_with_notices(B, Command::EndTurn).unwrap();
    assert!(
        !report
            .iter()
            .any(|ev| matches!(ev, Notice::Bankruptcy { .. }))
    );
    assert_eq!(view(&sim, A).player().bankruptcy_amenities, 1);
    assert_eq!(view(&sim, A).player().gold, 0);
    let tax = view(&sim, A).player().treasury_income;
    assert_eq!(tax.net, -2 * 6400);
    assert_eq!(tax.excluding_trade, 0);
    assert_eq!(sim.state().diplomacy().deals().iter().filter(|d|d.partner(A).is_some() && !(d.active && sim.state().is_at_war(d.from,d.to))).count(), 1);
}

#[test]
fn insolvent_payer_does_not_cap_the_other_treasury_and_war_ends_only_recurring_items() {
    let sim = setup(
        recurring(2),
        Payment {
            resources: vec![(ResourceKind::Silk, 1), (ResourceKind::Iron, 4)],
            ..Default::default()
        },
    );
    let mut sim = edit(&sim, |w| {
        w.player_mut(A).unwrap().set_gold(0);
        for x in [4, 5] {
            spawn(w, A, UnitKind::Knight, x);
        }
    });
    let due = -c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), A).net();
    assert!(due > 0);
    let report = sim.execute_with_notices(B, Command::EndTurn).unwrap();
    assert!(
        !report
            .iter()
            .any(|ev| matches!(ev, Notice::Bankruptcy { .. }))
    );
    assert_eq!(view(&sim, A).player().bankruptcy_amenities, 1);
    let mut war = switch(&sim, A);
    war.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    assert_eq!(war.state().diplomacy().deals().iter().filter(|d|d.partner(B).is_some() && !(d.active && war.state().is_at_war(d.from,d.to))).count(), 0);
    // Access and working deals close on declaration. The registered
    // accounts still participate in the very next tax, even after restore.
    assert_eq!(
        war.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| {
                d.active && d.partner(A).is_some() && war.state().is_at_war(d.from, d.to)
            })
            .count(),
        1
    );
    assert_eq!(
        view(&war, B)
            .luxury_supply(ResourceKind::Silk)
            .unwrap()
            .available(),
        0
    );
    let expected = view(&sim, B).player().gold
        + c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), B).net();
    let mut restored = edit(&war, |_| {});
    let report = war.execute_with_notices(A, Command::EndTurn).unwrap();
    assert_eq!(
        report,
        restored.execute_with_notices(A, Command::EndTurn).unwrap()
    );
    assert_eq!(war.state(), restored.state());
    assert_eq!(view(&war, B).player().gold, expected);
    assert_eq!(
        war.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| {
                d.active && d.partner(B).is_some() && war.state().is_at_war(d.from, d.to)
            })
            .count(),
        0
    );
    assert_eq!(
        view(&war, B)
            .luxury_supply(ResourceKind::Silk)
            .unwrap()
            .available(),
        1
    );
    assert_eq!(
        view(&war, A).player().strategic_amount(ResourceKind::Iron),
        4
    );
    assert_eq!(
        c6_sim::economy::treasury::gold_budget(war.rules(), war.state(), A).outgoing,
        0
    );

    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(view(&sim, B).player().gold, expected);
}

#[test]
fn quote_and_tax_round_corps_upkeep_and_only_tax_deducts_siphoned_gold() {
    let sim = setup(recurring(1), Payment::default());
    let mut sim = edit(&sim, |w| {
        let unit = spawn(w, A, UnitKind::Archer, 4);
        w.edit_unit(unit, |u| u.formation = MilitaryFormation::Corps);
        let city = w.state().players().get(A).unwrap().capital;
        w.edit_city(city, |c| c.siphoned_gold = 1);
    });
    let budget = c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), A);
    assert_eq!((budget.maintenance, budget.siphoned), (300, 100));
    assert_eq!(
        c6_sim::economy::treasury::tradable_income(sim.rules(), sim.state(), A),
        (budget.income / 100 - 3) as u32
    );
    sim.execute(B, Command::EndTurn).unwrap();
    assert_eq!(view(&sim, A).player().gold, 10000 + budget.net());
    let tax = view(&sim, A).player().treasury_income;
    assert_eq!(tax.net, view(&sim, A).player().gold_precise() - 10000 * 64);
    assert_eq!(tax.excluding_trade - tax.net, 5 * 6400);
    assert_eq!(
        c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), A).siphoned,
        0
    );
}

#[test]
fn shipped_fuel_pays_units_before_plants_and_the_lab_powers_after_science() {
    let sim = setup(recurring(1), Payment::default());
    let mut sim = edit(&sim, |w| {
        w.player_mut(B).unwrap().strategic_stock[ResourceKind::Oil.index()] = 3;
        let city = w.state().players().get(A).unwrap().capital;
        for (kind, x) in [(DistrictKind::IndustrialZone, 4), (DistrictKind::Campus, 2)] {
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(x),
                },
            );
        }
        for k in [
            BuildingKind::Factory,
            BuildingKind::OilPowerPlant,
            BuildingKind::Library,
            BuildingKind::University,
            BuildingKind::ResearchLab,
        ] {
            w.add_city_building(city, k);
        }
        spawn(w, A, UnitKind::Infantry, 4);
        let free = spawn(w, A, UnitKind::Infantry, 2);
        w.edit_unit_grants(free, |g| g.ignore_resource_maintenance = true);
        w.set_active_player(A);
    });
    sim.execute(
        A,
        Command::Deal(Offer {
            to: B,
            terms: Terms {
                request: Payment {
                    resources: vec![(ResourceKind::Oil, 3)],
                    ..Default::default()
                },
                ..Default::default()
            },
        }),
    )
    .unwrap();
    let mut sim = switch(&sim, B);
    sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
    let before = view(&sim, A);
    assert_eq!(before.net_military_supply(ResourceKind::Oil), Some(-1));
    assert_eq!(before.player().strategic_amount(ResourceKind::Oil), 3);
    let rate = c6_sim::economy::treasury::research_yields(sim.rules(), sim.state(), A).science;
    let report = sim.execute_with_notices(B, Command::EndTurn).unwrap();
    assert!(
        !report
            .iter()
            .any(|e| matches!(e, Notice::NegativeResourceRate { .. }))
    );
    let after = view(&sim, A);
    assert_eq!(
        after.player().tech_progress[TechKind::Rocketry.index()],
        rate
    );
    assert_eq!(after.player().power_fuel, [(ResourceKind::Oil, 2)]);
    let balance = after.player().resource_rate(ResourceKind::Oil);
    assert_eq!((balance.extracted, balance.units, balance.power), (0, 1, 2));
    assert_eq!(balance.net(), -3);
    assert_eq!(after.player().strategic_amount(ResourceKind::Oil), 0);
    assert!(c6_sim::economy::treasury::research_yields(sim.rules(), sim.state(), A).science > rate);
}

#[test]
fn only_expiring_payer_items_refresh_the_trade_sample_after_tax() {
    for payer in [A, B] {
        let sim = if payer == A {
            setup(recurring(2), Payment::default())
        } else {
            setup(Payment::default(), recurring(2))
        };
        let party = |s: &Simulator, id| view(s, id).player().treasury_income;
        let initial = party(&sim, payer);
        assert_eq!(
            initial.excluding_trade / 64,
            c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), payer)
                .income_excluding_trade()
        );
        let mut sim = edit(&sim, |w| w.set_turn(30));
        let a = view(&sim, A).player().gold_precise();
        let b = party(&sim, B);
        sim.execute(B, Command::EndTurn).unwrap();
        assert_eq!(
            sim.state()
                .diplomacy()
                .deals()
                .iter()
                .filter(|d| d.partner(A).is_some()
                    && !(d.active && sim.state().is_at_war(d.from, d.to)))
                .count(),
            0
        );
        let tax = party(&sim, A);
        assert_eq!(tax.net, view(&sim, A).player().gold_precise() - a);
        assert_eq!(party(&sim, B).net, b.net);
        if payer == A {
            assert_eq!(tax.excluding_trade, tax.net + 2 * 6400);
        } else {
            assert_eq!(tax.excluding_trade, tax.net - 2 * 6400);
            // The first activation was the recipient's. Global removal
            // leaves the payer's earlier contract sample until its own tax.
            assert_eq!(party(&sim, B), initial);
            assert_eq!(
                initial.excluding_trade / 64,
                c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), B).income + 200
            );
        }
        assert_eq!(party(&edit(&sim, |_| {}), A), tax);
    }
}
