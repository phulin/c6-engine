use super::*;
use c6_core::{BuildingKind, DistrictKind, ProjectKind, ResourceKind, UnitKind};
use c6_rules::{Device, GameSpeed, WeaponProject};
fn laser() -> ProductionItem {
    Project(ProjectKind::LagrangeLaser)
}
fn orbit(kind: PlayerKind, stock: i32, speed: GameSpeed) -> (Simulator, (CityId, CityId)) {
    let r = stock_rules();
    scenario_at_speed(&[kind, PlayerKind::Major, PlayerKind::Major], speed, |w| {
        let a = found(w, A, 2);
        let b = found(w, A, 8);
        found(w, B, 14);
        found(w, C, 20);
        for (city, x) in [(a, 3), (b, 9)] {
            economy::complete_item(
                w,
                city,
                District {
                    kind: DistrictKind::Spaceport,
                    plot: plot(x),
                },
            );
        }
        {
            w.set_space_stage(A, 4);
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Aluminum.index()) as u16),
                stock,
            );
        };
        for k in [ProjectKind::LagrangeLaser, ProjectKind::TerrestrialLaser] {
            {
                w.grant_tech(A, r.project(k).prereq_tech.unwrap());
            };
        }
        (a, b)
    })
}
fn check(sim: &Simulator, total: i32, free: i32) {
    let p = PlayerView::from_simulator(sim, A).unwrap();
    let k = ResourceKind::Aluminum;
    assert_eq!(
        (
            p.player().strategic_amount(k),
            p.available_strategic_resource(k)
        ),
        (total, free)
    );
}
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
fn cancel(sim: &mut Simulator, city: CityId) {
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
}

#[test]
fn resumed_project_reserves_each_time_but_spends_only_on_first_progress() {
    let (mut sim, (a, b)) = orbit(PlayerKind::Major, 90, GameSpeed::Standard);
    let item = laser();
    set(&mut sim, a, item);
    check(&sim, 90, 60);
    assert_eq!(credit(&mut sim, a, 200), None);
    check(&sim, 60, 60);
    set(&mut sim, a, Building(BuildingKind::Monument));
    queue(&mut sim, a, item);
    check(&sim, 60, 60);
    sim.execute(
        A,
        Command::City(CityOrder::MoveProduction {
            city: a,
            from: 1,
            to: 0,
        }),
    )
    .unwrap();
    assert_eq!(work(&sim, a), (200, 0));
    check(&sim, 60, 30);
    assert_eq!(credit(&mut sim, a, 300), None);
    check(&sim, 60, 30);
    cancel(&mut sim, a);
    check(&sim, 60, 30);
    set(&mut sim, a, item);
    assert_eq!(work(&sim, a), (500, 0));
    check(&sim, 60, 0);
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .production_cost(b, item),
        None
    );
    assert_eq!(credit(&mut sim, a, 1_000_000), Some(item));
    check(&sim, 60, 30);
    assert_eq!(
        sim.state().players().get(A).unwrap().space.lagrange_lasers,
        1
    );
    set(&mut sim, b, item);
    check(&sim, 60, 0);
    cancel(&mut sim, b);
    check(&sim, 60, 30);
}

#[test]
fn completion_resets_progress_before_removing_from_the_shared_reserve() {
    let (mut sim, (a, b)) = orbit(PlayerKind::Major, 60, GameSpeed::Standard);
    set(&mut sim, a, laser());
    set(&mut sim, b, laser());
    check(&sim, 60, 0);
    credit(&mut sim, a, 100);
    check(&sim, 30, 0);
    // CheckIfProjectFinished calls JustPopFront after resetting the
    // progress account. This releases the same resource in aggregate.
    assert_eq!(credit(&mut sim, a, 1_000_000), Some(laser()));
    check(&sim, 30, 30);
    assert_eq!(work(&sim, b), (0, 0));
    credit(&mut sim, b, 100);
    check(&sim, 0, 0);
}

#[test]
fn short_promoted_project_is_popped_without_spending_or_advancing_the_next_order() {
    let (mut sim, (a, b)) = orbit(PlayerKind::Major, 30, GameSpeed::Standard);
    set(&mut sim, a, Train(UnitKind::Warrior));
    queue(&mut sim, a, laser());
    queue(&mut sim, a, Building(BuildingKind::Monument));
    check(&sim, 30, 30);
    set(&mut sim, b, laser());
    check(&sim, 30, 0);
    cancel(&mut sim, a);
    let next = sim.state().cities().get(a).unwrap().active_order().unwrap();
    assert_eq!(next.item, Building(BuildingKind::Monument));
    assert_eq!(next.progress, 0);
    // The insufficient-stock project path calls JustPopFront, unlike
    // OnNewFrontUnit's raw pop, so it also decrements the global hold.
    check(&sim, 30, 30);
}

#[test]
fn invalidated_project_drops_its_credit_and_does_not_fund_the_promoted_order() {
    let (mut sim, (a, _)) = orbit(PlayerKind::Major, 30, GameSpeed::Standard);
    set(&mut sim, a, laser());
    queue(&mut sim, a, Building(BuildingKind::Monument));
    let mut s = sim.snapshot();
    let spaceport = s.board().district(plot(3)).unwrap();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_district_pillaged(spaceport, true);
    sim = Simulator::from_snapshot(s);
    assert_eq!(credit(&mut sim, a, 1300), None);
    check(&sim, 30, 30);
    assert_eq!(work(&sim, a), (0, 0));
    assert_eq!(
        sim.state()
            .cities()
            .get(a)
            .unwrap()
            .active_order()
            .unwrap()
            .item,
        Building(BuildingKind::Monument)
    );
}

#[test]
fn minor_projects_release_on_first_progress_but_not_cancel_or_completion() {
    let (mut sim, (a, b)) = orbit(PlayerKind::CityState, 120, GameSpeed::Standard);
    set(&mut sim, a, laser());
    cancel(&mut sim, a);
    check(&sim, 120, 90);
    set(&mut sim, b, laser());
    check(&sim, 120, 60);
    credit(&mut sim, b, 200);
    check(&sim, 90, 60);
    set(&mut sim, b, Project(ProjectKind::TerrestrialLaser));
    set(&mut sim, b, laser());
    check(&sim, 90, 30);
    assert_eq!(credit(&mut sim, b, 1_000_000), Some(laser()));
    check(&sim, 90, 30);
}

#[test]
fn stock_start_costs_use_each_speed_and_charge_exactly_the_project_rows() {
    let r = stock_rules();
    for (speed, amounts) in GameSpeed::ALL.into_iter().zip([
        [5, 10, 15],
        [6, 13, 20],
        [10, 20, 30],
        [15, 30, 45],
        [30, 60, 90],
    ]) {
        let (mut sim, (city, _)) = orbit(PlayerKind::Major, amounts[2], speed);
        set(&mut sim, city, laser());
        check(&sim, amounts[2], 0);
        assert_eq!(credit(&mut sim, city, 100), None);
        check(&sim, 0, 0);
        for (device, amount) in [
            (Device::Nuclear, amounts[0]),
            (Device::Thermonuclear, amounts[1]),
        ] {
            let def = r
                .projects
                .iter()
                .find(|p| p.weapon == Some(WeaponProject::Produce(device, ResourceKind::Uranium)))
                .unwrap();
            let item = Project(def.kind);
            let mut state = sim.snapshot();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            w.set_weapon_program(A, device, true);
            {
                if let Some(t) = def.prereq_tech {
                    w.grant_tech(A, t);
                }
            };
            {
                w.set_resource_stock(
                    A,
                    c6_core::ResourceKind::new((ResourceKind::Uranium.index()) as u16),
                    amount,
                );
            };
            let mut game = Simulator::from_snapshot(state);
            set(&mut game, city, item);
            assert_eq!(
                PlayerView::from_simulator(&game, A)
                    .unwrap()
                    .available_strategic_resource(ResourceKind::Uranium),
                0
            );
            assert_eq!(credit(&mut game, city, 100), None);
            assert_eq!(
                game.state()
                    .players()
                    .get(A)
                    .unwrap()
                    .strategic_amount(ResourceKind::Uranium),
                0
            );
        }
    }
}

#[test]
fn capture_clears_the_defenders_uninvested_front_before_ownership_changes() {
    let r = stock_rules();
    let (mut sim, (city, warrior)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        found(w, B, 17);
        economy::complete_item(
            w,
            city,
            District {
                kind: DistrictKind::Spaceport,
                plot: plot(9),
            },
        );
        {
            w.set_space_stage(B, 4);
        };
        {
            w.grant_tech(
                B,
                r.project(ProjectKind::LagrangeLaser).prereq_tech.unwrap(),
            );
        };
        {
            w.set_resource_stock(
                B,
                c6_core::ResourceKind::new((ResourceKind::Aluminum.index()) as u16),
                30,
            );
        };
        w.set_city_hp(city, 1);
        w.set_war(A, B, true);
        w.set_active_player(B);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    sim.execute(
        B,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item: laser(),
        }),
    )
    .unwrap();
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .available_strategic_resource(ResourceKind::Aluminum),
        0
    );
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(A);
    sim = Simulator::from_snapshot(state);
    attack(&mut sim, warrior, 8);
    assert_eq!(sim.state().cities().get(city).unwrap().owner, A);
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .available_strategic_resource(ResourceKind::Aluminum),
        30
    );
    check(&sim, 0, 0);
}

#[test]
fn canceling_an_unstarted_major_project_releases_stock_on_swap_and_replacement() {
    let (mut sim, (a, _)) = orbit(PlayerKind::Major, 30, GameSpeed::Standard);
    let fallback = Building(BuildingKind::Monument);
    set(&mut sim, a, laser());
    queue(&mut sim, a, fallback);
    check(&sim, 30, 0);
    sim.execute(
        A,
        Command::City(CityOrder::MoveProduction {
            city: a,
            from: 0,
            to: 1,
        }),
    )
    .unwrap();
    check(&sim, 30, 30);
    cancel(&mut sim, a);
    check(&sim, 30, 0);
    set(&mut sim, a, fallback);
    check(&sim, 30, 30);
}
