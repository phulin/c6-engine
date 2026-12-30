use super::*;
use c6_core::{TechKind, UnitKind};
use c6_rules::{CityState, Leader, ProjectYield};
use c6_sim::state::ProductionOrder;

fn queue(sim: &mut Simulator, city: CityId, item: ProductionItem) {
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: true,
            city,
            item,
        }),
    )
    .unwrap();
}

fn settle(sim: &Simulator, city: CityId) -> GameState {
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    economy::settle_city_activation(&mut state.world_with_rules(sim.rules(), &mut context), city);
    state
}

#[test]
fn unhappy_city_keeps_signed_q8_rate_through_forecast_credit_and_overflow() {
    let r = stock_rules();
    let (mut sim, city) = setup(|w, city| {
        w.edit_city(city, |c| {
            c.population = 5;
            c.worked_plots.clear();
        });
        assert_eq!(
            economy::amenity_modifiers(economy::city_net_amenities(r, w.state(), city)).1,
            -10
        );
    });
    let item = Train(UnitKind::Warrior);
    set(&mut sim, city, item);
    let display = economy::city_yields(r, sim.state(), city).production;
    let raw = display / 90 * 256;
    let ticks = raw - raw / 10;
    assert!(ticks > display * 256 / 100);
    let state = settle(&sim, city);
    let order = state.cities().get(city).unwrap().queue[0];
    assert_eq!(order.progress * 64 + i32::from(order.fraction), ticks * 25);

    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_city(city, |c| {
            let remaining = ticks * 25;
            let progress = c.queue[0].cost * 64 - remaining;
            c.queue[0].progress = progress / 64;
            c.queue[0].fraction = (progress % 64) as u8;
        });
    let sim = Simulator::from_snapshot(state);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.production_turns(city, item), Some(1));
    assert_eq!(v.income_and_production().1[0].turns(item), Some(1));
    let state = settle(&sim, city);
    let c = state.cities().get(city).unwrap();
    assert!(c.queue.is_empty());
    assert_eq!((c.production_overflow, c.overflow_fraction), (0, 0));
}

#[test]
fn buying_a_builder_reprices_training_without_spending_the_investment() {
    let r = stock_rules();
    let (mut sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, A, 9);
        found(w, B, 17);
        w.edit_player(A, |player| player.set_gold(100000));
        (city, other)
    });
    let item = Train(UnitKind::Builder);
    for id in [city, other] {
        set(&mut sim, id, item);
        credit(&mut sim, id, 350);
    }
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city,
            item,
        }),
    )
    .unwrap();
    let def = r.unit(UnitKind::Builder);
    let price = (def.cost + def.cost_progression) * 100;
    for id in [city, other] {
        let order = sim.state().cities().get(id).unwrap().queue[0];
        assert_eq!((order.item, order.progress, order.cost), (item, 350, price));
    }
    assert_eq!(credit(&mut sim, other, price - 350), Some(item));
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[0].cost,
        price + def.cost_progression * 100
    );
}

#[test]
fn invalidated_last_building_banks_only_the_untyped_city_rate() {
    let r = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major, PlayerKind::CityState], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        w.edit_player(B, |player| player.city_state = Some(CityState::Brussels));
        w.set_met(A, B);
        w.add_envoys(A, B, 1);
        w.edit_city(city, |c| {
            c.queue = vec![ProductionOrder {
                item: Building(c6_core::BuildingKind::Monument),
                cost: 6000,
                progress: 101,
                fraction: 17,
            }];
        });
        w.set_fallout(plot(2), 1);
        city
    });
    let base = economy::production_yield(r, sim.state(), city, Train(UnitKind::Warrior));
    assert!(economy::city_yields(r, sim.state(), city).production > base);
    let state = settle(&sim, city);
    let c = state.cities().get(city).unwrap();
    assert!(c.queue.is_empty());
    assert_eq!(c.production_overflow, base);
    assert_eq!(
        (c.suspended[0].progress, c.suspended[0].fraction),
        (101, 17)
    );
}

#[test]
fn projects_preview_the_current_kind_then_use_untyped_production_and_repeat_once_per_credit() {
    let r = stock_rules();
    let project = r
        .projects
        .iter()
        .find(|p| p.key == "campus_research_grants")
        .unwrap();
    let (mut sim, city) = scenario(
        &[PlayerKind::Major, PlayerKind::CityState, PlayerKind::Major],
        |w| {
            let city = found(w, A, 2);
            found(w, B, 17);
            found(w, C, 10);
            w.edit_player(B, |player| player.city_state = Some(CityState::Kabul));
            w.set_met(A, B);
            w.add_envoys(A, B, 1);
            economy::complete_item(
                w,
                city,
                District {
                    kind: project.district,
                    plot: plot(3),
                },
            );
            city
        },
    );
    let item = Project(project.kind);
    set(&mut sim, city, Train(UnitKind::Warrior));
    let active = economy::city_yields(r, sim.state(), city).production;
    assert_eq!(
        economy::production_yield(r, sim.state(), city, item),
        active
    );
    set(&mut sim, city, item);
    queue(&mut sim, city, item);
    assert!(economy::city_yields(r, sim.state(), city).production < active);
    assert_eq!(credit(&mut sim, city, 5200), Some(item));
    assert_eq!(work(&sim, city), (0, 0));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.production_overflow, 2700);
    assert_eq!(c.project_yields_q8[ProjectYield::Science as usize], 25 * 38);
    assert_eq!(credit(&mut sim, city, 100), Some(item));
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.queue.is_empty());
    assert_eq!(c.production_overflow, 0);
    assert_eq!(c.project_yields_q8[ProjectYield::Science as usize], 50 * 38);
}

#[test]
fn active_loser_invests_salvage_in_the_promoted_order_with_its_own_multiplier() {
    let r = stock_rules();
    let oracle = r.wonders.iter().find(|d| d.key == "oracle").unwrap();
    let (mut sim, (city, rival)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let rival = found(w, B, 17);
        for (owner, leader, x) in [(A, Leader::Trajan, 3), (B, Leader::QinShiHuang, 18)] {
            w.set_terrain(plot(x), Terrain::Grassland, true);
            w.edit_player_facts(owner, |p| {
                p.leader = Some(leader);
                p.civics.insert(oracle.prereq_civic.unwrap().index());
            });
        }
        w.edit_player(A, |player| {
            player
                .active_policies_mut()
                .push(c6_core::PolicyKind::Agoge)
        });
        (city, rival)
    });
    let oracle_at = |x| ProductionItem::Wonder {
        kind: oracle.kind,
        plot: plot(x),
    };
    set(&mut sim, city, oracle_at(3));
    assert_eq!(credit(&mut sim, city, 1199), None);
    queue(&mut sim, city, Train(UnitKind::Warrior));
    let mut state = sim.snapshot();
    economy::complete_item(
        &mut state.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
        rival,
        oracle_at(18),
    );
    let c = state.cities().get(city).unwrap();
    assert_eq!((c.production_salvage, c.production_overflow), (0, 0));
    assert_eq!(
        (c.queue[0].item, c.queue[0].progress),
        (Train(UnitKind::Warrior), 825)
    );
}

#[test]
fn reserved_site_applies_natural_wonder_adjacency_to_the_locked_district_quote() {
    let r = stock_rules();
    let (mut sim, city) = setup(|w, _| {
        let landmark = r
            .natural_wonders
            .iter()
            .position(|d| d.name == "Ik-Kil")
            .unwrap();
        w.set_natural_wonder(plot(4), c6_core::NaturalWonderKind::new(landmark as u16));
        w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Writing.index()));
    });
    let item = District {
        kind: c6_core::DistrictKind::Campus,
        plot: plot(3),
    };
    let turns = |state: &GameState| {
        economy::production_turns(r, state, state.cities().get(city).unwrap(), item, 100)
    };
    let quote = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .production_cost(city, item)
        .unwrap()
        / 100;
    assert_eq!(turns(sim.state()), Some(quote));
    set(&mut sim, city, item);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Mining.index()));
    assert_eq!(turns(w.state()), Some((quote * 2 + 2) / 3));
    economy::credit_production(&mut w, city, 100);
    let order = w.state().cities().get(city).unwrap().queue[0];
    assert_eq!((order.cost, order.progress), (quote * 100, 150));
}

#[test]
fn faith_purchase_reprices_waiting_and_suspended_builders_across_cities() {
    let (mut sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let other = found(w, A, 9);
        found(w, B, 17);
        w.edit_age(A, |a| {
            a.age = c6_rules::Age::Golden;
            a.dedications
                .insert(c6_rules::Dedication::Monumentality as usize);
        });
        let serfdom = stock_rules()
            .policies
            .iter()
            .find(|p| p.key == "serfdom")
            .unwrap();
        w.edit_player(A, |p| {
            p.active_policies_mut().push(serfdom.kind);
            p.set_faith(7000);
        });
        (city, other)
    });
    let item = Train(UnitKind::Builder);
    set(&mut sim, other, item);
    credit(&mut sim, other, 350);
    set(&mut sim, other, Train(UnitKind::Warrior));
    set(&mut sim, city, Train(UnitKind::Warrior));
    queue(&mut sim, city, item);
    queue(&mut sim, city, item);
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city,
            item: c6_sim::state::ProductionItem::Unit(UnitKind::Builder),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().faith, 0);
    let (_, builder) = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Builder)
        .unwrap();
    assert_eq!(builder.charges, 5);
    assert!(builder.movement.is_zero());
    let orders = &sim.state().cities().get(city).unwrap().queue;
    assert_eq!(
        orders.iter().map(|o| o.cost).collect::<Vec<_>>(),
        [4000, 5400, 5400]
    );
    let stored = sim.state().cities().get(other).unwrap().suspended[0];
    assert_eq!(
        (stored.item, stored.progress, stored.cost),
        (item, 350, 5400)
    );
    set(&mut sim, other, item);
    assert_eq!(credit(&mut sim, other, 4650), None);
    assert_eq!(credit(&mut sim, other, 400), Some(item));
    assert_eq!(sim.state().cities().get(city).unwrap().queue[2].cost, 5800);
}
