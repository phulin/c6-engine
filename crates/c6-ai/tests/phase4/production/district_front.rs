use super::*;
use c6_core::{BuildingKind, DistrictKind, ImprovementKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{DistrictRole, Feature};

fn enqueue(sim: &mut Simulator, city: CityId, item: ProductionItem) {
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
fn cancel(sim: &mut Simulator, city: CityId, index: usize) {
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index }),
    )
    .unwrap();
}

#[test]
fn tail_plan_preserves_locked_work_and_terrain_until_first_activation() {
    let r = stock_rules();
    let p = plot(3);
    let (mut sim, city) = setup(|w, _| {
        let player = w.player_mut(A).unwrap();
        player.techs.insert(TechKind::Writing.index());
        player.techs.insert(TechKind::Mining.index());
        player.techs.insert(
            r.resource(ResourceKind::Wheat)
                .harvest
                .unwrap()
                .tech
                .index(),
        );
        w.set_resource(p, ResourceKind::Wheat);
        w.set_feature(p, Feature::Woods);
        w.set_improvement(p, ImprovementKind::Farm);
    });
    let item = District {
        kind: DistrictKind::Campus,
        plot: p,
    };
    sim.execute(A, Command::City(CityOrder::ManageCitizen { city, plot: p }))
        .unwrap();
    set(&mut sim, city, Train(UnitKind::Scout));
    enqueue(&mut sim, city, item);
    cancel(&mut sim, city, 1);
    assert_eq!(credit(&mut sim, city, 150), None);
    enqueue(&mut sim, city, item);
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!(c.locked_plots, [p]);
    assert_eq!(c.worked_plots, [p]);
    assert_eq!(s.board().district(p), None);
    assert_eq!(s.board().improvement(p), Some(ImprovementKind::Farm));
    assert_eq!(s.board().resource(p), Some(ResourceKind::Wheat));
    assert_eq!(s.board().feature(p), Feature::Woods);
    sim.execute(
        A,
        Command::City(CityOrder::MoveProduction {
            city,
            from: 1,
            to: 0,
        }),
    )
    .unwrap();
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert!(c.locked_plots.is_empty());
    assert!(!c.worked_plots.contains(&p));
    assert_eq!(s.board().improvement(p), None);
    assert_eq!(s.board().resource(p), None);
    assert_eq!(s.board().feature(p), Feature::None);
    let id = s.board().district(p).unwrap();
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .own_district_yields(id),
        Some(c6_core::Yields::ZERO)
    );
    cancel(&mut sim, city, 0);
    assert_eq!(sim.state().board().district(p), Some(id));
    assert_eq!(work(&sim, city), (150, 0));
}

#[test]
fn site_can_change_cities_before_activation_but_not_after() {
    let p = plot(5);
    let (mut sim, (a, b)) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 3);
        let b = found(w, A, 7);
        found(w, B, 17);
        w.claim_plot_for_city(a, p);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Writing.index());
        (a, b)
    });
    let item = District {
        kind: DistrictKind::Campus,
        plot: p,
    };
    let backup = Train(UnitKind::Warrior);
    set(&mut sim, a, Train(UnitKind::Scout));
    enqueue(&mut sim, a, item);
    enqueue(&mut sim, a, backup);
    sim.execute(
        A,
        Command::City(CityOrder::SwapTileOwner { city: b, plot: p }),
    )
    .unwrap();
    set(&mut sim, b, item);
    assert_eq!(credit(&mut sim, b, 500), None);
    cancel(&mut sim, b, 0);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.production_cost(a, item), None);
    assert!(!view.iter_swappable_plots(a).any(|tile| tile == p));
    cancel(&mut sim, a, 0);
    assert_eq!(
        sim.state()
            .cities()
            .get(a)
            .unwrap()
            .active_order()
            .unwrap()
            .item,
        backup
    );
    set(&mut sim, b, item);
    assert_eq!(work(&sim, b), (500, 0));
}

#[test]
fn changed_specialty_capacity_drops_the_plan_without_clearing_its_tile() {
    let r = stock_rules();
    let (mut sim, city) = setup(|w, _| {
        let player = w.player_mut(A).unwrap();
        player.techs.insert(TechKind::Writing.index());
        player.techs.insert(
            r.district(DistrictKind::HolySite)
                .prereq_tech
                .unwrap()
                .index(),
        );
        w.set_improvement(plot(1), ImprovementKind::Farm);
    });
    let first = District {
        kind: DistrictKind::Campus,
        plot: plot(3),
    };
    let competing = District {
        kind: DistrictKind::HolySite,
        plot: plot(1),
    };
    set(&mut sim, city, Train(UnitKind::Scout));
    enqueue(&mut sim, city, first);
    enqueue(&mut sim, city, competing);
    enqueue(&mut sim, city, Building(BuildingKind::Monument));
    cancel(&mut sim, city, 0);
    assert_eq!(credit(&mut sim, city, 100000), Some(first));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(
        c.active_order().unwrap().item,
        Building(BuildingKind::Monument)
    );
    assert_eq!(sim.state().board().district(plot(1)), None);
    assert_eq!(
        sim.state().board().improvement(plot(1)),
        Some(ImprovementKind::Farm)
    );
}

#[test]
fn city_state_front_uses_the_current_forecast_and_resumes_its_locked_cost() {
    let (mut sim, city) = scenario(
        &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
        |w| {
            let city = found(w, A, 2);
            found(w, B, 11);
            found(w, C, 19);
            w.player_mut(A)
                .unwrap()
                .techs
                .insert(TechKind::Writing.index());
            city
        },
    );
    let item = District {
        kind: DistrictKind::Campus,
        plot: plot(3),
    };
    set(&mut sim, city, Train(UnitKind::Warrior));
    enqueue(&mut sim, city, item);
    let quote = sim.state().cities().get(city).unwrap().queue[1].cost;
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .player_mut(A)
        .unwrap()
        .techs
        .insert(TechKind::Mining.index());
    let mut sim = Simulator::from_snapshot(state);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let forecast = v
        .district_forecast_cost(city, DistrictKind::Campus, plot(3))
        .unwrap();
    assert!(forecast > quote);
    assert_eq!(v.production_cost(city, item), Some(forecast));
    let cost = sim.state().cities().get(city).unwrap().queue[0].cost;
    assert_eq!(credit(&mut sim, city, cost), Some(Train(UnitKind::Warrior)));
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[0].cost,
        forecast
    );
    assert_eq!(credit(&mut sim, city, 275), None);
    cancel(&mut sim, city, 0);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        v.district_forecast_cost(city, DistrictKind::Campus, plot(3)),
        None
    );
    assert_eq!(v.district_progress(city, DistrictKind::Campus), Some(2));
    assert_eq!(
        v.own_city(city).unwrap().previous_production,
        Some(c6_sim::state::PreviousProduction::Unit(UnitKind::Warrior))
    );
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .district_progress(city, DistrictKind::Campus),
        None
    );
    assert_eq!(v.production_cost(city, item), Some(forecast));
    assert!(v.iter_district_sites(city).any(|order| order == item));
    set(&mut sim, city, item);
    assert_eq!(work(&sim, city), (275, 0));
}

#[test]
fn empire_limit_applies_to_activated_sites_and_their_preview() {
    let r = stock_rules();
    let d = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Government)
        .unwrap();
    let (mut sim, (a, b)) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 2);
        let b = found(w, A, 9);
        found(w, B, 17);
        w.player_mut(A)
            .unwrap()
            .civics
            .insert(d.prereq_civic.unwrap().index());
        (a, b)
    });
    set(&mut sim, a, Train(UnitKind::Scout));
    enqueue(
        &mut sim,
        a,
        District {
            kind: d.kind,
            plot: plot(3),
        },
    );
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.district_forecast_cost(b, d.kind, plot(10)).is_some());
    set(
        &mut sim,
        b,
        District {
            kind: d.kind,
            plot: plot(10),
        },
    );
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.district_forecast_cost(a, d.kind, plot(3)).is_none());
    cancel(&mut sim, a, 0);
    assert!(sim.state().cities().get(a).unwrap().queue.is_empty());
    assert_eq!(sim.state().board().district(plot(3)), None);
}

#[test]
fn capture_removes_started_sites_and_leaves_never_activated_tiles_intact() {
    let (mut sim, (city, warrior)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        w.edit_city(city, |c| {
            c.hp = 1;
            c.population = 4;
        });
        let player = w.player_mut(B).unwrap();
        player.techs.insert(TechKind::Writing.index());
        player.techs.insert(
            stock_rules()
                .district(DistrictKind::HolySite)
                .prereq_tech
                .unwrap()
                .index(),
        );
        w.set_improvement(plot(9), ImprovementKind::Farm);
        w.set_war(A, B, true);
        let warrior = spawn(w, A, UnitKind::Warrior, 7);
        w.set_active_player(B);
        (city, warrior)
    });
    sim.execute(
        B,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item: District {
                kind: DistrictKind::Campus,
                plot: plot(7),
            },
        }),
    )
    .unwrap();
    sim.execute(
        B,
        Command::City(CityOrder::Produce {
            append: true,
            city,
            item: District {
                kind: DistrictKind::HolySite,
                plot: plot(9),
            },
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let id = state.board().district(plot(7)).unwrap();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(A);
    sim = Simulator::from_snapshot(state);
    attack(&mut sim, warrior, 8);
    assert!(sim.state().districts().get(id).is_none());
    assert!(sim.state().cities().get(city).unwrap().queue.is_empty());
    assert_eq!(
        sim.state().board().improvement(plot(9)),
        Some(ImprovementKind::Farm)
    );
    assert_eq!(sim.state().board().owner(plot(9)), Some(A));
}

#[test]
fn capacity_counts_placed_and_pillaged_sites_but_not_unplaced_queue_entries() {
    let r = stock_rules();
    let (mut sim, city) = setup(|w, city| {
        let p = w.player_mut(A).unwrap();
        p.techs.insert(TechKind::Writing.index());
        p.techs.insert(
            r.district(DistrictKind::HolySite)
                .prereq_tech
                .unwrap()
                .index(),
        );
        w.edit_city(city, |c| {
            c.queue.clear();
            c.population = 3;
        });
    });
    let check = |sim: &Simulator, used, limit| {
        let view = PlayerView::from_simulator(sim, A).unwrap();
        let (_, forecasts) = view.research_and_production();
        let cap = forecasts[0].district_capacity();
        assert_eq!(cap, economy::DistrictCapacity { used, limit });
        let holy = District {
            kind: DistrictKind::HolySite,
            plot: plot(1),
        };
        assert_eq!(
            view.production_cost(city, holy).is_some(),
            cap.available() > 0
        );
        assert!(
            view.district_forecast_cost(city, DistrictKind::HolySite, plot(1))
                .is_some()
        );
        assert!(
            PlayerView::from_simulator(sim, B)
                .unwrap()
                .own_district_at(plot(3))
                .is_none()
        );
    };
    let campus = District {
        kind: DistrictKind::Campus,
        plot: plot(3),
    };
    set(&mut sim, city, Train(UnitKind::Warrior));
    enqueue(&mut sim, city, campus);
    check(&sim, 0, 1);
    cancel(&mut sim, city, 0);
    check(&sim, 1, 1);
    cancel(&mut sim, city, 0);
    check(&sim, 1, 1);
    set(&mut sim, city, campus);
    assert_eq!(credit(&mut sim, city, 50000), Some(campus));
    check(&sim, 1, 1);
    let mut state = sim.snapshot();
    let site = state.board().district(plot(3)).unwrap();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_district(site, |d| d.pillaged = true);
    sim = Simulator::from_snapshot(state);
    check(&sim, 1, 1);
    set(&mut sim, city, ProductionItem::RepairDistrict(site));
    check(&sim, 1, 1);
    for (population, extras, limit) in [(4, 0, 2), (6, 1, 3), (7, 0, 3), (1, 0, 1)] {
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_city(city, |c| {
                c.population = population;
                c.engineers.districts = extras;
            });
        sim = Simulator::from_snapshot(state);
        check(&sim, 1, limit);
    }
}
