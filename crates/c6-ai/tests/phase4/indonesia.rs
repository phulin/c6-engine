use super::*;
use c6_core::{DistrictKind, Yields};
use c6_core::{ImprovementKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{Channel, Feature, Leader, TargetKind};
use c6_sim::{CityOrder, MovementOrder, UnitOrder};
use c6_sim::{
    combat,
    modifiers::Evaluation,
    movement::{NavView, prepare_step, route},
};
fn unit(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|u| u.key == key)
        .unwrap()
        .kind
}
fn indonesia(w: &mut WorldMut<'_>) {
    let p = w.player_mut(A).unwrap();
    p.leader = Some(Leader::Gitarja);
    p.unique_units.insert(unit("indonesian_jong").index());
}
fn district(w: &mut WorldMut<'_>, city: CityId, kind: DistrictKind, x: u32) {
    economy::complete_item(
        w,
        city,
        c6_sim::state::ProductionItem::District {
            kind,
            plot: plot(x),
        },
    );
}

#[test]
fn nusantara_pairs_shallow_tiles_including_lakes_and_boosts_coastal_centers_and_entertainment() {
    let r = stock_rules();
    for (kind, y) in [
        (DistrictKind::Campus, Yields::whole(0, 0, 0, 1, 0, 0)),
        (DistrictKind::HolySite, Yields::whole(0, 0, 0, 0, 0, 1)),
        (
            DistrictKind::IndustrialZone,
            Yields::whole(0, 1, 0, 0, 0, 0),
        ),
        (DistrictKind::TheaterSquare, Yields::whole(0, 0, 0, 0, 1, 0)),
        (DistrictKind::EntertainmentComplex, Yields::ZERO),
    ] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            indonesia(w);
            let home = found(w, A, 3);
            found(w, B, 19);
            district(w, home, kind, 4);
            let a = w.state().board().geometry().neighbors_raw(plot(4));
            let shared = *a
                .iter()
                .find(|&&p| w.state().board().geometry().distance(plot(3), p) == 1)
                .unwrap();
            w.set_terrain(shared, Terrain::Coast, false);
            w.set_feature(shared, Feature::Lake);
            w.set_terrain(plot(5), Terrain::Coast, false);
            home
        });
        let mut ctx = Evaluation::for_city(r, sim.state(), A, city);
        let center = sim.state().board().district(plot(3)).unwrap();
        assert_eq!(
            economy::district_output(r, sim.state(), center)
                .unwrap()
                .faith,
            200
        );
        assert_eq!(
            economy::district_adjacency_yields(r, sim.state(), DistrictKind::CityCenter, plot(3))
                .faith,
            0
        );
        let other = sim.state().board().district(plot(4)).unwrap();
        assert_eq!(
            economy::district_output(r, sim.state(), other)
                .unwrap()
                .faith,
            y.faith
        );
        ctx.plot = Some(plot(4));
        assert_eq!(
            ctx.sum_yields(TargetKind::City, Channel::DistrictAdjacencyFlat),
            y
        );
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .player_mut(A)
            .unwrap()
            .leader = None;
        assert_eq!(
            economy::city_net_amenities(r, sim.state(), city)
                - economy::city_net_amenities(r, &state, city),
            i32::from(kind == DistrictKind::EntertainmentComplex)
        );
    }
}

#[test]
fn exalted_goddess_counts_each_coastal_center_once_and_excludes_deep_water() {
    let r = stock_rules();
    let (sim, home) = scenario(&[PlayerKind::Major; 2], |w| {
        indonesia(w);
        found(w, B, 18);
        found(w, A, 3)
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let faith = |s: &GameState| {
        let center = s.board().district(plot(3)).unwrap();
        (
            economy::district_output(r, s, center).unwrap().faith,
            economy::city_yields(r, s, home).faith,
        )
    };
    let (_, base) = faith(w.state());
    w.set_terrain(plot(2), Terrain::Ocean, false);
    assert_eq!(faith(w.state()), (0, base));
    for x in [2, 4] {
        w.set_terrain(plot(x), Terrain::Coast, false);
        assert_eq!(faith(w.state()), (200, base + 200));
    }
    w.player_mut(A).unwrap().leader = None;
    assert_eq!(faith(w.state()), (0, base));
}

#[test]
fn kampung_checks_revealed_adjacent_resource_and_converts_only_boat_food_to_tourism() {
    let r = stock_rules();
    let (mut sim, (city, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
        indonesia(w);
        let home = found(w, A, 3);
        found(w, B, 18);
        for x in [4, 5] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let builder = spawn(w, A, UnitKind::Builder, 4);
        w.edit_unit(builder, |u| u.embarked = true);
        let legal = |w: &WorldMut<'_>| {
            economy::can_build_improvement(r, w.state(), A, builder, ImprovementKind::Kampung)
                .is_ok()
        };
        w.set_resource(plot(5), ResourceKind::Fish);
        c6_sim::visibility::refresh_all(w);
        assert!(!legal(w));
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Shipbuilding.index());
        assert!(legal(w));
        w.player_mut(A).unwrap().leader = None;
        assert!(!legal(w));
        w.player_mut(A).unwrap().leader = Some(Leader::Gitarja);
        let archaeology = r.archaeology.unwrap();
        w.player_mut(A)
            .unwrap()
            .civics
            .insert(archaeology.heritage.index());
        w.set_resource(plot(5), archaeology.shipwreck);
        assert!(!legal(w));
        w.set_resource(plot(5), ResourceKind::Oil);
        assert!(!legal(w));
        w.set_resource(plot(5), ResourceKind::Fish);
        w.set_resource(plot(4), ResourceKind::Fish);
        assert!(!legal(w));
        w.set_resource(plot(4), ResourceKind::NONE);
        w.set_improvement(plot(5), ImprovementKind::FishingBoats);
        (home, builder)
    });
    let tile = |s: &GameState| economy::plot_yields(r, s, plot(4), Some(A));
    let tourism = |s: &GameState| c6_sim::progression::culture::player_tourism_per_turn(r, s, A);
    let base = tile(sim.state());
    let housing = economy::city_housing(r, sim.state(), city);
    let original = tourism(sim.state());
    sim.execute(
        A,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: ImprovementKind::Kampung,
        }),
    )
    .unwrap();
    assert_eq!(tile(sim.state()) - base, Yields::whole(1, 1, 0, 0, 0, 0));
    assert_eq!(tourism(sim.state()), original);
    assert_eq!(economy::city_housing(r, sim.state(), city), housing + 1);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let p = w.player_mut(A).unwrap();
    p.techs.insert(TechKind::Flight.index());
    p.techs.insert(
        r.techs
            .iter()
            .find(|d| d.key == "mass_production")
            .unwrap()
            .kind
            .index(),
    );
    p.civics.insert(
        r.civics
            .iter()
            .find(|d| d.key == "civil_engineering")
            .unwrap()
            .kind
            .index(),
    );
    assert_eq!(tile(w.state()) - base, Yields::whole(1, 2, 0, 0, 0, 0));
    assert_eq!(economy::city_housing(r, w.state(), city), housing + 2);
    assert_eq!(tourism(w.state()), original + 1);
    w.set_improvement_pillaged(plot(5), true);
    assert_eq!(tourism(w.state()), original);
    w.set_improvement_pillaged(plot(4), true);
    assert_eq!(tile(w.state()), base);
    assert_eq!(economy::city_housing(r, w.state(), city), housing);
}

#[test]
fn faith_buys_jong_at_inland_harbor_without_niter_but_cannot_buy_the_replaced_frigate() {
    let r = stock_rules();
    let jong = unit("indonesian_jong");
    let (mut sim, (home, foreign)) = scenario(&[PlayerKind::Major; 2], |w| {
        indonesia(w);
        let home = found(w, A, 3);
        let foreign = found(w, B, 18);
        w.claim_plot_for_city(home, plot(5));
        w.set_terrain(plot(5), Terrain::Coast, false);
        w.set_terrain(plot(17), Terrain::Coast, false);
        let p = w.player_mut(A).unwrap();
        p.set_faith(60000);
        p.civics.insert(r.unit(jong).prereq_civic.unwrap().index());
        p.techs.insert(TechKind::Sailing.index());
        w.player_mut(B)
            .unwrap()
            .techs
            .insert(TechKind::Sailing.index());
        assert!(economy::faith_purchase_cost_hundredths(r, w.state(), home, jong).is_err());
        district(w, home, DistrictKind::Harbor, 5);
        (home, foreign)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.purchase_cost(
            home,
            c6_sim::state::ProductionItem::Unit(jong),
            c6_sim::economy::Currency::Faith
        ),
        Some(60000)
    );
    assert!(
        view.purchase_cost(
            home,
            c6_sim::state::ProductionItem::Unit(UnitKind::Galley),
            c6_sim::economy::Currency::Faith
        )
        .is_some()
    );
    assert!(
        view.purchase_cost(
            home,
            c6_sim::state::ProductionItem::Unit(UnitKind::Warrior),
            c6_sim::economy::Currency::Faith
        )
        .is_none()
    );
    assert!(
        view.purchase_cost(
            home,
            c6_sim::state::ProductionItem::Unit(unit("frigate")),
            c6_sim::economy::Currency::Faith
        )
        .is_none()
    );
    assert!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .purchase_cost(
                foreign,
                c6_sim::state::ProductionItem::Unit(UnitKind::Galley),
                c6_sim::economy::Currency::Faith
            )
            .is_none()
    );
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city: home,
            item: c6_sim::state::ProductionItem::Unit(jong),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().faith, 0);
    let ship = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == jong)
        .unwrap()
        .1;
    assert_eq!(ship.plot, plot(5));
}

#[test]
fn ignore_shores_uses_the_religious_layer_only_and_works_in_observed_routes() {
    let (mut sim, (apostle, worker)) = scenario(&[PlayerKind::Major; 2], |w| {
        indonesia(w);
        found(w, A, 2);
        found(w, B, 18);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Shipbuilding.index());
        w.set_terrain(plot(7), Terrain::Coast, false);
        (
            spawn(w, A, UnitKind::Apostle, 6),
            spawn(w, A, UnitKind::Builder, 6),
        )
    });
    assert_eq!(
        prepare_step(sim.world(), A, worker, plot(7)).unwrap().cost,
        MovementPoints::from_whole(3)
    );
    for x in [7, 8] {
        let plan = prepare_step(sim.world(), A, apostle, plot(x)).unwrap();
        let path = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .spatial_queries(Default::default())
            .route(apostle, plot(x))
            .unwrap()[0];
        if x == 7 {
            assert_eq!(plan.cost, MovementPoints::ONE);
        }
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: apostle,
                to: plot(x),
            }),
        )
        .unwrap();
        let u = sim.state().units().get(apostle).unwrap();
        // Ignore Shores removes the surcharge, but placement still
        // caps the apostle at two before charging the first step.
        assert_eq!(
            (Some(u.movement), u.embarked),
            (path.unit_remaining, x == 7)
        );
        assert_eq!(u.movement, MovementPoints::from_whole(8 - x));
    }
}

#[test]
fn jong_escort_allows_either_member_to_issue_orders_and_preserves_individual_domains() {
    let r = stock_rules();
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        indonesia(w);
        found(w, A, 3);
        found(w, B, 19);
        for x in 4..=9 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Shipbuilding.index());
        (
            spawn(w, A, unit("indonesian_jong"), 3),
            spawn(w, A, UnitKind::Builder, 3),
        )
    });
    let strength = |s: &Simulator| {
        combat::evaluate_unit_strength(
            s.world(),
            guard,
            true,
            AttackMode::Ranged,
            None,
            plot(3),
            plot(4),
        )
    };
    let base = strength(&sim);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_escort(guard, charge)
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::Escort { guard, charge }),
    )
    .unwrap();
    assert_eq!(strength(&sim), base + 5);
    let mut rt = SimRuntime::rebuild(sim.state());
    for id in [guard, charge] {
        assert_eq!(
            c6_sim::movement::max_movement(r, sim.state(), id),
            MovementPoints::from_whole(5)
        );
        let path = route(r, sim.state(), &mut rt, id, plot(9), NavView::Actual, 1000).unwrap();
        assert_eq!(path.len(), 6);
        // The Jong lends five moves, but the builder's base embarked
        // allowance is two. The next path node pays that difference.
        assert_eq!(path[0].exit_cost, MovementPoints::from_whole(3));
        assert_eq!(path[1].remaining, MovementPoints::ZERO);
        assert_eq!(path[1].turn, 0);
        assert_eq!(path[2].turn, 1);
        assert_eq!(path[4].remaining, MovementPoints::from_whole(2));
        assert_eq!(path[5].remaining, MovementPoints::from_whole(1));
        assert!(path.iter().all(|a| a.embarked == (id == charge)));
    }
    for (id, x) in [(guard, 4), (charge, 5), (charge, 6)] {
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .iter_legal_step_moves(id)
                .collect::<Vec<_>>()
                .contains(&plot(x))
        );
        let predicted = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .spatial_queries(Default::default())
            .route(id, plot(x))
            .unwrap()[0];
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: id,
                to: plot(x),
            }),
        )
        .unwrap();
        for member in [guard, charge] {
            let u = sim.state().units().get(member).unwrap();
            assert_eq!(
                (u.plot, u.embarked, u.movement),
                (
                    plot(x),
                    member == charge,
                    if member == guard {
                        predicted.remaining
                    } else {
                        MovementPoints::from_whole(5u32.saturating_sub(x))
                    }
                )
            );
        }
    }
    let state = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut sim = Simulator::from_snapshot(state);
    assert!(sim.state().units().get(charge).unwrap().movement.is_zero());
    sim.execute(
        A,
        Command::Movement(MovementOrder::BreakEscort { unit: charge }),
    )
    .unwrap();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!view.can_step(charge, plot(7)));
    assert!(view.can_step(guard, plot(7)));
    assert!(view.can_escort(guard, charge));
}

#[test]
fn ordinary_naval_guard_waits_for_embarked_combat_charge_then_keeps_its_own_balance() {
    let r = stock_rules();
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 19);
        for x in 4..=8 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Shipbuilding.index());
        (
            spawn(w, A, UnitKind::Galley, 3),
            spawn(w, A, UnitKind::Warrior, 3),
        )
    });
    sim.execute(
        A,
        Command::Movement(MovementOrder::Escort { guard, charge }),
    )
    .unwrap();
    let mut rt = SimRuntime::rebuild(sim.state());
    for id in [guard, charge] {
        let path = route(r, sim.state(), &mut rt, id, plot(7), NavView::Actual, 1000).unwrap();
        assert_eq!(path[0].remaining, MovementPoints::ONE);
        assert_eq!(path[1].remaining, MovementPoints::ZERO);
        assert_eq!(path[2].remaining, MovementPoints::ONE);
        assert!(path.iter().all(|x| x.embarked == (id == charge)));
    }
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: charge,
            to: plot(4),
        }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: guard,
            to: plot(5),
        }),
    )
    .unwrap();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!view.can_step(guard, plot(6)));
    assert!(!view.can_step(charge, plot(6)));
    sim.execute(
        A,
        Command::Movement(MovementOrder::BreakEscort { unit: guard }),
    )
    .unwrap();
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_step(guard, plot(6))
    );
}

#[test]
fn kampung_projection_agrees_with_placement_after_fish_harvest() {
    use c6_sim::BuilderAction::HarvestResource;
    for (feature, adjacent) in [
        (Feature::None, true),
        (Feature::Lake, true),
        (Feature::None, false),
    ] {
        let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
            indonesia(w);
            found(w, A, 3);
            found(w, B, 18);
            w.player_mut(A)
                .unwrap()
                .techs
                .insert(TechKind::Shipbuilding.index());
            w.player_mut(A)
                .unwrap()
                .techs
                .insert(TechKind::CelestialNavigation.index());
            for x in [4, 5] {
                w.set_terrain(plot(x), Terrain::Coast, false);
                w.set_feature(plot(x), feature);
            }
            w.set_resource(plot(4), ResourceKind::Fish);
            if adjacent {
                w.set_resource(plot(5), ResourceKind::Fish);
            }
            let builder = spawn(w, A, UnitKind::Builder, 4);
            w.edit_unit(builder, |u| u.embarked = true);
            builder
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let (direct, forecast) = v.worker_prospects(plot(4));
        assert!(!direct.contains(&ImprovementKind::Kampung));
        assert!(
            !v.worker_improvements_at(plot(4))
                .contains(&ImprovementKind::Kampung)
        );
        for plan in [forecast, v.worker_clearing(plot(4))] {
            assert_eq!(
                plan.is_some_and(
                    |(a, kinds)| a == HarvestResource && kinds.contains(&ImprovementKind::Kampung)
                ),
                adjacent
            );
        }
        sim.execute(
            A,
            Command::Unit(UnitOrder::BuilderAction {
                builder,
                action: HarvestResource,
            }),
        )
        .unwrap();
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.worker_improvements_at(plot(4))
                .contains(&ImprovementKind::Kampung),
            adjacent
        );
    }
}

#[test]
fn jong_promotion_notice_is_private_ordered_and_dismissible() {
    let (mut sim, [first, second]) = scenario(&[PlayerKind::Major; 2], |w| {
        indonesia(w);
        found(w, A, 3);
        found(w, B, 18);
        w.player_mut(A)
            .unwrap()
            .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
        let ships = [4, 5].map(|x| {
            w.set_terrain(plot(x), Terrain::Coast, false);
            let id = spawn(w, A, unit("indonesian_jong"), x);
            w.edit_unit(id, |u| {
                u.xp = 15;
                u.movement = MovementPoints::ZERO;
            });
            id
        });
        let scout = spawn(w, B, UnitKind::Scout, 17);
        w.edit_unit(scout, |u| u.xp = 15);
        for id in [scout, ships[1], ships[0], ships[1]] {
            w.check_promotion_notification(id);
        }
        ships
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.promotion_notice().eq([second, first]));
    assert!(view.iter_legal_promotions(first).next().is_none());
    assert!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .promotion_notice()
            .next()
            .is_none()
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.remove_unit(second);
    assert!(w.state().promotion_notice(A).eq([first]));
    sim = Simulator::from_snapshot(state);
    let dismiss = Command::Unit(UnitOrder::DismissPromotionNotice);
    sim.execute(A, dismiss.clone()).unwrap();
    assert!(sim.validate(A, &dismiss).is_err());
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.check_promotion_notification(first);
    assert!(w.state().promotion_notice(A).next().is_none());
    assert!(w.state().units().get(first).unwrap().can_promote());
    w.edit_unit(first, |u| {
        u.level = 1;
        u.xp = 45;
    });
    w.check_promotion_notification(first);
    assert!(w.state().promotion_notice(A).eq([first]));
    w.transfer_unit(first, B);
    assert!(w.state().promotion_notice(A).next().is_none());
}

#[test]
fn upgrading_to_jong_and_forming_a_fleet_recheck_unspent_xp() {
    let r = stock_rules();
    let jong = unit("indonesian_jong");
    let (sim, (old, partner)) = scenario(&[PlayerKind::Major; 2], |w| {
        indonesia(w);
        found(w, A, 3);
        found(w, B, 18);
        let p = w.player_mut(A).unwrap();
        p.set_human_difficulty(Some(c6_rules::Difficulty::Deity));
        p.set_gold(100_000);
        p.civics.insert(r.unit(jong).prereq_civic.unwrap().index());
        p.civics.insert(
            r.civics
                .iter()
                .find(|c| c.unlocks_formation == Some(c6_rules::MilitaryFormation::Corps))
                .unwrap()
                .kind
                .index(),
        );
        for x in [4, 5] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let old = spawn(w, A, unit("quadrireme"), 4);
        w.edit_unit(old, |u| u.xp = 15);
        w.check_promotion_notification(old);
        (old, spawn(w, A, jong, 5))
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    assert!(w.state().promotion_notice(A).eq([old]));
    let plan = economy::actions::prepare_upgrade(r, w.state(), A, old).unwrap();
    assert_eq!(plan.next_kind, jong);
    let new = economy::actions::apply_upgrade(&mut w, A, plan);
    assert!(w.state().promotion_notice(A).next().is_none());
    w.check_promotion_notification(new);
    assert!(w.state().promotion_notice(A).eq([new]));
    w.dismiss_promotion_notice(A);
    w.edit_unit(new, |u| u.movement = MovementPoints::ONE);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        A,
        Command::Unit(UnitOrder::MergeUnits {
            primary: new,
            reinforcement: partner,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    assert!(w.state().promotion_notice(A).next().is_none());
    w.check_promotion_notification(new);
    assert!(w.state().promotion_notice(A).eq([new]));
}
