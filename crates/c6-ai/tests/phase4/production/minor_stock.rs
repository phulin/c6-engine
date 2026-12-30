use super::*;
use c6_core::{ResourceKind, UnitKind};

fn minor(stock: i32) -> (Simulator, CityId) {
    scenario(
        &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
        |w| {
            let city = found(w, A, 2);
            found(w, B, 14);
            found(w, C, 21);
            w.clear_city_queue(city);
            w.set_city_population(city, 3);
            {
                w.grant_tech(A, c6_core::TechKind::IronWorking);
            };
            {
                w.set_gold(A, 150000);
                w.set_resource_stock(
                    A,
                    c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                    stock,
                );
            };
            city
        },
    )
}

fn check(s: &GameState, total: i32, free: i32) {
    let p = s.players().get(A).unwrap();
    assert_eq!(p.strategic_amount(ResourceKind::Iron), total);
    assert_eq!(economy::stockpile::available(p, ResourceKind::Iron), free);
}

#[test]
fn initial_settler_can_found_but_civilization_level_blocks_production_and_purchase() {
    let (sim, city) = minor(0);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let item = Train(UnitKind::Settler);
    assert!(!v.trainable_unit_type(UnitKind::Settler));
    assert!(!v.iter_city_construction(city).any(|x| x == item));
    assert_eq!(
        v.purchase_cost(city, item, c6_sim::economy::Currency::Gold),
        None
    );
    assert!(
        sim.validate(
            A,
            &Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                city,
                item
            })
        )
        .is_err()
    );
    let mut p = v.player().clone();
    for kind in [
        PlayerKind::FreeCities,
        PlayerKind::Barbarian,
        PlayerKind::Major,
    ] {
        p.kind = kind;
        assert_eq!(
            economy::trainable_unit_type(sim.rules(), &p, UnitKind::Settler),
            kind == PlayerKind::Major
        );
    }
}

#[test]
fn short_front_drops_and_tries_next_even_though_training_is_offered() {
    let (mut sim, city) = minor(19);
    let sword = Train(UnitKind::Swordsman);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_city_construction(city)
            .any(|item| item == sword)
    );
    set(&mut sim, city, sword);
    assert!(sim.state().cities().get(city).unwrap().queue.is_empty());
    set(&mut sim, city, Train(UnitKind::Warrior));
    for item in [sword, Train(UnitKind::Slinger)] {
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
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    assert_eq!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .active_order()
            .unwrap()
            .item,
        Train(UnitKind::Slinger)
    );
    check(sim.state(), 19, 19);
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city,
            item: sword,
        }),
    )
    .unwrap();
    check(sim.state(), 0, 0);
}

#[test]
fn minor_holds_survive_cancellation_restore_first_credit_completion_and_transfer() {
    let (mut sim, city) = minor(40);
    let sword = Train(UnitKind::Swordsman);
    set(&mut sim, city, sword);
    check(sim.state(), 40, 20);
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: true,
            city,
            item: Train(UnitKind::Slinger),
        }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 1 }),
    )
    .unwrap();
    check(sim.state(), 40, 20);
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    check(sim.state(), 40, 20);
    set(&mut sim, city, sword);
    check(sim.state(), 40, 0);
    assert_eq!(credit(&mut sim, city, 100), None);
    check(sim.state(), 40, 0);
    set(&mut sim, city, Train(UnitKind::Slinger));
    set(&mut sim, city, sword);
    assert_eq!(work(&sim, city), (300, 0));
    assert_eq!(credit(&mut sim, city, 10000), Some(sword));
    check(sim.state(), 40, 0);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_city(city, B);
    check(&state, 40, 0);
    assert!(
        state
            .players()
            .get(B)
            .unwrap()
            .strategic_reservations
            .is_empty()
    );
}

#[test]
fn purchase_charges_owned_stock_and_cannot_use_an_alternate_spawn_plot() {
    let (mut sim, city) = minor(20);
    let item = Train(UnitKind::Swordsman);
    set(&mut sim, city, item);
    let cmd = Command::City(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Gold,
        city,
        item,
    });
    sim.execute(A, cmd.clone()).unwrap();
    check(sim.state(), 0, -20);
    assert_eq!(
        PlayerView::from_simulator(&sim, A).unwrap().purchase_cost(
            city,
            item,
            c6_sim::economy::Currency::Gold
        ),
        None
    );
    assert!(sim.execute(A, cmd).is_err());
    assert_eq!(credit(&mut sim, city, 10000), Some(item));
    check(sim.state(), 0, -20);
    assert_eq!(
        sim.state()
            .units()
            .iter()
            .filter(|(_, u)| u.owner == A && u.kind == UnitKind::Swordsman)
            .count(),
        2
    );
}
