use super::*;
use c6_core::{BuildingKind, PolicyKind, UnitKind};
use c6_sim::CityOrder;
use c6_sim::state::ProductionItem::{self, Building, District, Project, Unit as Train};

fn setup(configure: impl FnOnce(&mut WorldMut<'_>, CityId)) -> (Simulator, CityId) {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        configure(w, city);
        city
    })
}
fn set(sim: &mut Simulator, city: CityId, item: ProductionItem) {
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            city,
            item,
        }),
    )
    .unwrap();
}
fn credit(sim: &mut Simulator, city: CityId, amount: i32) -> Option<ProductionItem> {
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let result = economy::credit_production(&mut w, city, amount);
    c6_sim::visibility::refresh_all(&mut w);
    let saved = serde_json::to_vec(&state).unwrap();
    *sim = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap());
    result
}
fn work(sim: &Simulator, city: CityId) -> (i32, u8) {
    let order = sim
        .state()
        .cities()
        .get(city)
        .unwrap()
        .active_order()
        .unwrap();
    (order.progress, order.fraction)
}

#[test]
fn switches_preserve_unit_building_and_project_work_independently() {
    let r = stock_rules();
    let p = r
        .projects
        .iter()
        .find(|p| p.key == "bread_and_circuses")
        .unwrap();
    let (mut sim, city) = setup(|w, city| {
        economy::complete_item(
            w,
            city,
            District {
                kind: p.district,
                plot: plot(3),
            },
        );
    });
    let items = [
        Train(UnitKind::Warrior),
        Building(BuildingKind::Monument),
        Project(p.kind),
    ];
    for (i, item) in items.into_iter().enumerate() {
        set(&mut sim, city, item);
        assert_eq!(credit(&mut sim, city, 500 + i as i32 * 125), None);
    }
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    assert_eq!(sim.state().cities().get(city).unwrap().suspended.len(), 3);
    for (i, item) in items.into_iter().enumerate() {
        set(&mut sim, city, item);
        assert_eq!(work(&sim, city), (500 + i as i32 * 125, 0));
    }
    assert_eq!(credit(&mut sim, city, 1750), Some(Project(p.kind)));
    set(&mut sim, city, Project(p.kind));
    assert_eq!(work(&sim, city), (0, 0));
}

#[test]
fn repeated_units_share_one_progress_account_across_reorder_cancel_and_finish() {
    let (mut sim, city) = setup(|_, _| {});
    let item = Train(UnitKind::Warrior);
    set(&mut sim, city, item);
    credit(&mut sim, city, 1500);
    for _ in 0..2 {
        sim.execute(
            A,
            Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Append,
                city,
                item,
            }),
        )
        .unwrap();
    }
    sim.execute(
        A,
        Command::City(CityOrder::MoveProduction {
            city,
            from: 0,
            to: 2,
        }),
    )
    .unwrap();
    assert_eq!(work(&sim, city), (1500, 0));
    assert_eq!(sim.state().cities().get(city).unwrap().queue[2].progress, 0);
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    assert_eq!(work(&sim, city), (1500, 0));
    assert_eq!(credit(&mut sim, city, 2500), Some(item));
    assert_eq!(work(&sim, city), (0, 0));
    assert!(sim.state().cities().get(city).unwrap().suspended.is_empty());
}

#[test]
fn repeated_builders_use_the_live_price_when_the_first_copy_finishes() {
    let r = stock_rules();
    let (mut sim, city) = setup(|_, _| {});
    let item = Train(UnitKind::Builder);
    set(&mut sim, city, item);
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Append,
            city,
            item,
        }),
    )
    .unwrap();
    let first = r.unit(UnitKind::Builder).cost * 100;
    let extra = r.unit(UnitKind::Builder).cost_progression * 100;
    assert!(extra > 0);
    assert_eq!(credit(&mut sim, city, first), Some(item));
    assert_eq!(credit(&mut sim, city, first), None);
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[0].cost,
        first + extra
    );
    assert_eq!(credit(&mut sim, city, extra), Some(item));
}

#[test]
fn saved_work_and_new_chops_receive_the_active_multiplier_but_overflow_is_capped() {
    for (stored, harvest, expected) in [(0, 3000, 0), (0, 4500, 500), (2000, 2000, 0)] {
        let (mut sim, city) = setup(|w, city| {
            w.add_active_policy(A, PolicyKind::Agoge);
            w.set_city_production_overflow_stored(city, stored);
        });
        let item = Train(UnitKind::Warrior);
        set(&mut sim, city, item);
        assert_eq!(credit(&mut sim, city, harvest), Some(item));
        assert_eq!(
            sim.state().cities().get(city).unwrap().production_overflow,
            expected
        );
    }
    let (mut sim, city) = setup(|w, city| {
        w.add_active_policy(A, PolicyKind::Agoge);
        w.set_city_production_overflow_stored(city, 200);
    });
    set(&mut sim, city, Train(UnitKind::Warrior));
    credit(&mut sim, city, 100);
    assert_eq!(work(&sim, city), (450, 0));
}

#[test]
fn q8_production_survives_suspension_and_serialization_without_cent_rounding() {
    let (mut sim, city) = setup(|w, _| w.set_leader(A, Some(c6_rules::Leader::MansaMusa)));
    let item = Building(BuildingKind::Monument);
    set(&mut sim, city, item);
    // -30% is -77/256. One hammer invests 179/256, or 69 + 59/64 hundredths.
    credit(&mut sim, city, 100);
    assert_eq!(work(&sim, city), (69, 59));
    set(&mut sim, city, Train(UnitKind::Scout));
    credit(&mut sim, city, 100);
    set(&mut sim, city, item);
    assert_eq!(work(&sim, city), (69, 59));
    credit(&mut sim, city, 6300);
    assert_eq!(work(&sim, city), (4475, 0));
}

#[test]
fn unassigned_turn_production_rolls_forward_only_once() {
    let (sim, city) = setup(|_, _| {});
    let expected = economy::city_yields(sim.state(), city).production;
    assert!(expected > 0);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    economy::settle_city_activation(&mut w, city);
    assert_eq!(
        w.state().cities().get(city).unwrap().production_overflow,
        expected
    );
    let mut sim = Simulator::from_snapshot(state);
    set(&mut sim, city, Train(UnitKind::Scout));
    credit(&mut sim, city, 100);
    credit(&mut sim, city, 200);
    assert_eq!(work(&sim, city), (expected + 300, 0));
}

#[test]
fn repairing_a_holy_site_uses_hojos_district_multiplier() {
    let (mut sim, city) = setup(|w, city| {
        w.set_leader(A, Some(c6_rules::Leader::Hojo));
        w.grant_tech(A, c6_core::TechKind::Astrology);
        economy::complete_item(
            w,
            city,
            District {
                kind: c6_core::DistrictKind::HolySite,
                plot: plot(3),
            },
        );
        let d = w.state().board().district(plot(3)).unwrap();
        w.set_district_pillaged(d, true);
    });
    let d = sim.state().board().district(plot(3)).unwrap();
    set(&mut sim, city, ProductionItem::RepairDistrict(d));
    credit(&mut sim, city, 100);
    assert_eq!(work(&sim, city), (200, 0));
}

#[path = "production/climate.rs"]
mod climate;
#[path = "production/coast.rs"]
mod coast;
#[path = "production/disasters.rs"]
mod disasters;
#[path = "production/dispatch.rs"]
mod dispatch;
#[path = "production/industry.rs"]
mod industry;
#[path = "production/projects.rs"]
mod projects;
#[path = "production/stockpile.rs"]
mod stockpile;
#[path = "production/successors.rs"]
mod successors;

#[path = "production/bonus.rs"]
mod bonus;
#[path = "production/geothermal.rs"]
mod geothermal;
#[path = "production/natural.rs"]
mod natural;

#[test]
fn production_turns_use_shared_investment_overflow_and_current_modifiers() {
    let (mut sim, city) = setup(|w, city| {
        w.add_active_policy(A, PolicyKind::Agoge);
        w.set_city_production_overflow_stored(city, 500);
    });
    let unit = Train(UnitKind::Warrior);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let rate = v.city_yields(city).production * 256 / 100 * 384 / 256;
    assert_eq!(
        v.production_turns(city, unit),
        Some((35 * 256 + rate - 1) / rate)
    );
    assert!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .production_turns(city, unit)
            .is_none()
    );
    set(&mut sim, city, unit);
    credit(&mut sim, city, 100);
    set(&mut sim, city, Building(BuildingKind::Monument));
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        v.production_turns(city, unit),
        Some((31 * 256 + rate - 1) / rate)
    );
    let (sim, city) = setup(|w, city| w.set_city_production_overflow_stored(city, 5000));
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .production_turns(city, unit),
        Some(1)
    );
}

#[test]
fn project_collection_order_and_prerequisites_survive_internal_id_order() {
    use c6_rules::{Device, WeaponProject};
    let rules = stock_rules();
    let lookup = |device| {
        rules
            .projects
            .iter()
            .find(|p| matches!(p.weapon,Some(WeaponProject::Unlock(d)) if d==device))
            .unwrap()
    };
    let first = lookup(Device::Nuclear);
    let second = lookup(Device::Thermonuclear);
    assert_eq!(second.prerequisite, Some(first.kind));
    assert_eq!((first.collection_index, second.collection_index), (7, 8));
    let (sim, city) = setup(|w, _| {
        w.grant_tech(A, second.prereq_tech.unwrap());
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.production_cost(city, Project(second.kind)).is_none());
    assert!(v.production_turns(city, Project(second.kind)).is_some());
}

#[path = "production/minor_stock.rs"]
mod minor_stock;

#[path = "production/building_sites.rs"]
mod building_sites;

#[path = "production/district_front.rs"]
mod district_front;

#[path = "production/project_holds.rs"]
mod project_holds;

#[path = "production/phoenicia.rs"]
mod phoenicia;

#[test]
fn production_credits_follow_prerequisite_era_and_class_after_policy_change() {
    let r = stock_rules();
    let contract = r
        .policies
        .iter()
        .find(|p| p.key == "feudal_contract")
        .unwrap()
        .kind;
    for (policy, kind, credited) in [
        (PolicyKind::Agoge, UnitKind::Slinger, 150),
        (contract, UnitKind::Slinger, 100),
        (contract, UnitKind::Archer, 150),
    ] {
        let (mut sim, city) = setup(|w, _| {
            w.add_active_policy(A, policy);
            if kind == UnitKind::Archer {
                w.grant_tech(A, r.unit(UnitKind::Archer).prereq_tech.unwrap());
            }
        });
        let item = Train(kind);
        set(&mut sim, city, item);
        assert_eq!(credit(&mut sim, city, 100), None);
        assert_eq!(work(&sim, city), (credited, 0));
    }
}

#[path = "production/city_states.rs"]
mod city_states;

#[path = "production/lifecycle.rs"]
mod queue_lifecycle;

#[test]
fn indexed_queue_edits_keep_progress_and_activate_only_the_final_front() {
    use c6_sim::state::QueuePlacement::*;
    let (mut sim, city) = setup(|_, _| {});
    let produce = |kind, placement| {
        Command::City(CityOrder::Produce {
            city,
            item: Train(kind),
            placement,
        })
    };
    let queue = |sim: &Simulator| {
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .queue
            .iter()
            .map(|o| o.item)
            .collect::<Vec<_>>()
    };
    use UnitKind::{Builder, Scout, Warrior};
    sim.execute(A, produce(Warrior, Append)).unwrap();
    credit(&mut sim, city, 600);
    sim.execute(A, produce(Scout, Insert(0))).unwrap();
    sim.execute(A, produce(Builder, Insert(1))).unwrap();
    assert_eq!(queue(&sim), [Train(Scout), Train(Builder), Train(Warrior)]);
    sim.execute(
        A,
        Command::City(CityOrder::SwapProduction {
            city,
            from: 0,
            to: 2,
        }),
    )
    .unwrap();
    assert_eq!(queue(&sim), [Train(Warrior), Train(Builder), Train(Scout)]);
    assert_eq!(work(&sim, city), (600, 0));
    sim.execute(A, produce(Scout, Replace(1))).unwrap();
    assert_eq!(queue(&sim), [Train(Warrior), Train(Scout), Train(Scout)]);
    assert!(
        sim.execute(
            A,
            Command::City(CityOrder::MoveProduction {
                city,
                from: 1,
                to: 1
            })
        )
        .is_err()
    );
    for _ in 0..2 {
        sim.execute(
            A,
            Command::City(CityOrder::CancelProduction { city, index: 99 }),
        )
        .unwrap();
    }
    assert_eq!(queue(&sim), [Train(Warrior)]);
    assert_eq!(work(&sim, city), (600, 0));
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 99 }),
    )
    .unwrap();
    assert!(queue(&sim).is_empty());
}
