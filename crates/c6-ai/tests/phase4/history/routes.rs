use super::*;
use c6_core::RouteTier::{
    self, Ancient as AncientRoad, Classical as ClassicalRoad, Industrial as IndustrialRoad,
    Modern as ModernRoad, Railroad,
};
use c6_core::{ResourceKind, TechKind, UnitKind};
use c6_rules::{Channel, CompiledRules, ModifierDef, ModifierOp, Predicate, TargetKind};
use c6_sim::state::ProductionItem;

fn build(engineer: UnitId) -> Command {
    Command::Unit(UnitOrder::BuildRoute { engineer })
}

fn check(sim: &Simulator, unit: UnitId, tier: Option<RouteTier>) {
    let actor = sim.state().active_player();
    assert_eq!(
        c6_sim::economy::routes::prepare(sim.rules(), sim.state(), actor, unit)
            .map(|plan| plan.tier),
        tier
    );
    assert_eq!(sim.validate(actor, &build(unit)).is_ok(), tier.is_some());
}

#[test]
fn engineer_roads_spend_a_charge_and_railroads_require_both_unreserved_resources() {
    let r = stock_rules();
    let (sim, (engineer, foreign, builder, water, home)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 17);
        w.set_terrain(plot(8), Terrain::Coast, false);
        let water = spawn(w, A, UnitKind::MilitaryEngineer, 8);
        w.set_unit_embarked(water, true);
        w.set_route(plot(5), AncientRoad);
        w.set_route_pillaged(plot(5), true);
        w.set_era(A, Industrial);
        (
            spawn(w, A, UnitKind::MilitaryEngineer, 5),
            spawn(w, B, UnitKind::MilitaryEngineer, 17),
            spawn(w, A, UnitKind::Builder, 4),
            water,
            home,
        )
    });
    check(&sim, engineer, Some(IndustrialRoad));
    for id in [foreign, builder, water] {
        check(&sim, id, Option::None);
    }
    for charges in [1, 2] {
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_charges(engineer, charges);
        let mut branch = Simulator::from_snapshot(s);
        branch.execute(A, build(engineer)).unwrap();
        assert_eq!(branch.state().board().route(plot(5)), IndustrialRoad);
        assert_eq!(
            branch
                .state()
                .units()
                .get(engineer)
                .map(|u| (u.charges, u.movement)),
            (charges > 1).then_some((1, MovementPoints::ZERO))
        );
    }
    for (iron, coal, reserve, allowed) in [
        (0, 1, false, false),
        (1, 0, false, false),
        (20, 1, true, false),
        (21, 1, true, true),
        (1, 1, false, true),
    ] {
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        {
            w.grant_tech(A, TechKind::SteamPower);
        };
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                iron,
            );
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Coal.index()) as u16),
                coal,
            );
        };
        {
            w.grant_tech(A, TechKind::IronWorking);
        };
        let mut branch = Simulator::from_snapshot(s);
        if reserve {
            branch
                .execute(
                    A,
                    Command::City(CityOrder::Produce {
                        append: false,
                        city: home,
                        item: ProductionItem::Unit(UnitKind::Swordsman),
                    }),
                )
                .unwrap();
        }
        check(&branch, engineer, allowed.then_some(Railroad));
        let before = branch.snapshot();
        let result = branch.execute(A, build(engineer));
        assert_eq!(result.is_ok(), allowed);
        if !allowed {
            assert_eq!(branch.state(), &before);
            continue;
        }

        let state = branch.state();
        let p = state.players().get(A).unwrap();
        assert_eq!(state.board().route(plot(5)), Railroad);
        assert_eq!(p.strategic_amount(ResourceKind::Iron), iron - 1);
        assert_eq!(p.strategic_amount(ResourceKind::Coal), 0);
        let u = state.units().get(engineer).unwrap();
        assert_eq!((u.charges, u.movement), (2, MovementPoints::ZERO));
        let c = state.climate();
        assert_eq!(
            c.route_emissions,
            r.resource(ResourceKind::Coal).co2_per_resource
        );
        assert_eq!(c.unit_emissions, 0);
        assert_eq!(c.account(A).unwrap().fuels[0].total.weighted_q8, 256);
        assert_eq!(score(state, A), score(&before, A));
    }
}

#[test]
fn railroad_tracks_include_pillaged_segments_and_foreign_centers_but_only_count_owned_endpoints() {
    let (sim, pairs) = scenario(&[PlayerKind::Major; 3], |w| {
        [(A, 1), (B, 13)].map(|(owner, x)| {
            found(w, owner, x);
            found(w, C, x + 4);
            found(w, owner, x + 8);
            {
                w.grant_tech(owner, TechKind::SteamPower);
            };
            {
                w.set_resource_stock(
                    owner,
                    c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                    3,
                );
                w.set_resource_stock(
                    owner,
                    c6_core::ResourceKind::new((ResourceKind::Coal.index()) as u16),
                    3,
                );
            };
            for dx in [1, 3, 5, 7] {
                w.set_route(plot(x + dx), Railroad);
            }
            w.set_route_pillaged(plot(x + 3), true);
            (
                owner,
                [2, 6, 8].map(|dx| spawn(w, owner, UnitKind::MilitaryEngineer, x + dx)),
            )
        })
    });
    let mut state = sim.snapshot();
    for ((owner, units), points) in pairs.into_iter().zip([3, 2]) {
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_active_player(owner);
        let start = score(&state, owner);
        let x = if owner == A { 1 } else { 13 };
        for (id, earned) in units.into_iter().zip([0, points, points]) {
            let mut sim = Simulator::from_snapshot(state);
            check(&sim, id, Some(Railroad));
            sim.execute(owner, build(id)).unwrap();
            assert_eq!(score(sim.state(), owner), start + earned);
            state = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
            assert_eq!(
                sim.state().first_railroad(owner),
                state.first_railroad(owner)
            );
            if earned == 0 {
                assert!(sim.state().first_railroad(owner).is_none());
                continue;
            }
            let record = sim.state().first_railroad(owner).unwrap();
            assert_eq!(record.plot, plot(x + 6));
            assert_eq!(record.world_first, owner == A);
            assert_eq!(
                record.cities,
                [format!("City {x}"), format!("City {}", x + 8)]
            );
            let id = state.city_at_plot(plot(x)).unwrap().0;
            state
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .set_city_name(id, "Renamed".into());
        }
    }
}

#[test]
fn era_upgrades_keep_pillage_and_higher_tiers_and_only_touch_owned_routes() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        w.set_route(plot(1), Railroad);
        w.set_route(plot(3), AncientRoad);
        w.set_route_pillaged(plot(3), true);
        w.set_route(plot(4), AncientRoad);
        let tech = r.techs.iter().find(|t| t.era == Classical).unwrap();
        w.set_current_tech(A, Some(tech.kind));
        assert!(progression::credit_science(w, A, 999999).is_some());
        progression::activate_era(w, A);
        assert_eq!(w.state().board().route(plot(2)), ClassicalRoad);
        assert!(w.state().board().is_route_pillaged(plot(3)));
        let civic = r.civics.iter().find(|c| c.era == Modern).unwrap();
        w.set_current_civic(A, Some(civic.kind));
        assert!(progression::credit_culture(w, A, 999999).is_some());
        progression::activate_era(w, A);
        let b = w.state().board();
        assert_eq!(
            [1, 2, 3, 4, 18].map(|x| b.route_tier(plot(x))),
            [Railroad, ModernRoad, ModernRoad, AncientRoad, AncientRoad]
        );
        assert!(b.is_route_pillaged(plot(3)));
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: c6_core::DistrictKind::Campus,
                plot: plot(5),
            },
        );
        assert_eq!(w.state().board().route(plot(5)), ModernRoad);
        found(w, A, 9);
        assert_eq!(w.state().board().route(plot(9)), ModernRoad);
    });
}

#[test]
fn improved_road_uses_the_plot_owners_bonus_and_never_grants_rail() {
    let r = stock_rules();
    let mut defs = r.rules.clone();
    let policy = defs.policies[0].kind;
    defs.policies[0].modifiers.push(ModifierDef {
        target: TargetKind::Player,
        channel: Channel::ImprovedRouteLevel,
        predicate: Predicate::Always,
        op: ModifierOp::Add(1),
    });
    let rules = CompiledRules::new(defs);
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.add_active_policy(B, policy);
        let home = spawn(w, A, UnitKind::MilitaryEngineer, 3);
        let foreign = spawn(w, A, UnitKind::MilitaryEngineer, 17);
        let tier = |w: &WorldMut<'_>, unit| {
            economy::routes::prepare(&rules, w.state(), A, unit)
                .unwrap()
                .tier
        };
        assert_eq!(tier(w, home), AncientRoad);
        assert_eq!(tier(w, foreign), ClassicalRoad);
        w.set_era(A, Modern);
        assert_eq!(tier(w, foreign), ModernRoad);
    });
}
