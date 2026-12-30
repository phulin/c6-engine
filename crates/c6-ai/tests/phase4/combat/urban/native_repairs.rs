//! Local city replays from CIVVIS docs/eval/2026-10-26-released-queue-keeps-paid-work/
//! native-events.jsonl.gz. Replay the displayed production as whole credits.
//! The logs expose subsequent progress, not the internal overflow account.
use super::*;
use c6_core::BuildingKind;
use c6_rules::GameSpeed::{Online, Standard};
use c6_sim::state::ProductionOrder;

fn select(sim: &mut Simulator, city: CityId, item: ProductionItem) {
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    )
    .unwrap();
}

fn credit(sim: &mut Simulator, city: CityId, production: i32) -> Option<ProductionItem> {
    let mut state = sim.snapshot();
    let result = economy::credit_production(
        &mut state.world_with_rules(stock_rules(), &mut c6_sim::SimRuntime::setup()),
        city,
        production * 100,
    );
    *sim = Simulator::from_snapshot(state);
    result
}

#[test]
fn repair_price_controls_credit_on_the_following_library() {
    let r = stock_rules();
    // 393218, T151 frame 1 through T153 frame 0. Standard is the XP2
    // counterfactual with the same incoming yields and starting damage.
    for (speed, quote, library_progress) in [(Online, 1, 19), (Standard, 3, 17)] {
        let (mut sim, city) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            let city = found(w, A, 7);
            found(w, B, 20);
            w.edit_player_facts(A, |facts| {
                facts.techs.insert(
                    r.building(BuildingKind::Library)
                        .prereq_tech
                        .unwrap()
                        .index(),
                )
            });
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind: c6_core::DistrictKind::Campus,
                    plot: plot(6),
                },
            );
            w.add_city_building(city, BuildingKind::AncientWalls);
            w.edit_city(city, |c| {
                c.outer_max_hp = 100;
                c.outer_hp = 70;
            });
            city
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.production_cost(city, repair()), Some(quote * 100));
        select(&mut sim, city, repair());
        assert_eq!(credit(&mut sim, city, 10), Some(repair()));
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(
            (c.outer_hp, c.production_overflow),
            (100, (10 - quote) * 100)
        );
        select(&mut sim, city, Building(BuildingKind::Library));
        assert_eq!(credit(&mut sim, city, 10), None);
        assert_eq!(
            sim.state()
                .cities()
                .get(city)
                .unwrap()
                .active_order()
                .unwrap()
                .progress,
            library_progress * 100
        );
    }
}

#[test]
fn a_full_repair_releases_the_suspended_wall_upgrade() {
    // 327684, T210 frame 1 through T212 frame 0. The resumed Castle
    // already has 89 of 110. Its last 21 comes from 13 + 8 carried.
    let r = stock_rules();
    let upgrade = Building(BuildingKind::MedievalWalls);
    let (mut sim, city) = scenario_at_speed(&[PlayerKind::Major; 2], Online, |w| {
        let city = found(w, A, 7);
        found(w, B, 20);
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(
                r.building(BuildingKind::MedievalWalls)
                    .prereq_tech
                    .unwrap()
                    .index(),
            )
        });
        w.add_city_building(city, BuildingKind::AncientWalls);
        w.edit_city(city, |c| {
            c.outer_max_hp = 100;
            c.outer_hp = 0;
            c.suspended.push(ProductionOrder {
                item: upgrade,
                progress: 8900,
                cost: 11000,
                fraction: 0,
            });
        });
        city
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.production_cost(city, repair()), Some(500));
    assert_eq!(view.production_cost(city, upgrade), None);
    select(&mut sim, city, repair());
    assert_eq!(credit(&mut sim, city, 13), Some(repair()));
    assert_eq!(sim.state().cities().get(city).unwrap().outer_hp, 100);
    select(&mut sim, city, upgrade);
    let order = sim
        .state()
        .cities()
        .get(city)
        .unwrap()
        .active_order()
        .unwrap();
    assert_eq!((order.cost, order.progress), (11000, 8900));
    assert_eq!(credit(&mut sim, city, 13), Some(upgrade));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(
        (c.outer_hp, c.outer_max_hp, c.production_overflow),
        (200, 200, 0)
    );
}

#[test]
fn zero_quote_still_needs_enough_production_to_mend_the_damage() {
    // CIVVIS docs/performance/2026-10-15-native-base-world-cost.input.events.jsonl.gz
    // T194 frame 0, 65536. Only the offer is recorded. The two credits
    // exercise XP2 CheckIfProjectFinished on both speeds.
    for speed in [Online, Standard] {
        let (mut sim, city) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            let city = found(w, A, 7);
            found(w, B, 20);
            steel(w, A);
            w.edit_city(city, |c| c.outer_hp = 392);
            city
        });
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .production_cost(city, repair()),
            Some(0)
        );
        select(&mut sim, city, repair());
        assert_eq!(credit(&mut sim, city, 0), None);
        assert_eq!(sim.state().cities().get(city).unwrap().outer_hp, 392);
        assert_eq!(credit(&mut sim, city, 1), Some(repair()));
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!((c.outer_hp, c.production_overflow), (400, 100));
    }
}
