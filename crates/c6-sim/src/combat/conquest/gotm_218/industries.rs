use super::*;
use crate::modifiers::{self, EvalContext};
use c6_core::{ResourceKind, Yields};
use c6_rules::{Channel, CompiledRules, Content, Feature, GreatPersonClass, TargetKind};

pub(super) fn enabled() -> (std::sync::Arc<CompiledRules>, c6_rules::StockIds) {
    c6_rules::catalog::build_stock_rules_with_content(Content {
        monopolies: true,
        ..Content::INSTALLED
    })
}

fn resource(r: &CompiledRules, key: &str) -> ResourceKind {
    r.resources.iter().find(|k| k.key == key).unwrap().kind
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_final_industries() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (rules, ids) = enabled();
    let r = &*rules;
    let industry = r.industry.as_ref().unwrap().kind;
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let owner = PlayerId::new(0);
    let plots = d["end"]["plots"].as_array().unwrap();
    assert_eq!(
        plots
            .iter()
            .filter(|p| p["im"] == "IMPROVEMENT_INDUSTRY")
            .count(),
        8
    );
    for (index, center, key, terrain) in [
        (788, 872, "cotton", Terrain::Grassland),
        (892, 893, "jade", Terrain::Plains),
        (1972, 2057, "cocoa", Terrain::Plains),
        (3234, 3319, "tobacco", Terrain::Plains),
        (3908, 3824, "silver", Terrain::Tundra),
    ] {
        let p = PlotId::new(index);
        let row = &plots[p.index()];
        assert_eq!(row["im"], "IMPROVEMENT_INDUSTRY");
        assert_eq!(row["r"], format!("RESOURCE_{}", key.to_uppercase()));
        assert_eq!(row["o"], 0);
        assert_eq!(row["p"], false);
        assert!(
            d["cities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["plot"] == center && c["id"] == row["oc"])
        );
        let city = lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
        // Reconstruct outer-ring assignment from the recorded owning-city ID.
        if w.state().board().city_owner(p).is_none() {
            w.claim_plot_for_city(city, p);
        }
        assert_eq!(w.state().board().city_owner(p), Some(city));
        w.set_terrain(p, terrain, false);
        if index == 1972 {
            assert_eq!(row["f"], "FEATURE_JUNGLE");
            w.set_feature(p, Feature::Rainforest);
        }
        let k = resource(r, key);
        w.set_resource(p, k);
        let base = economy::plot_yields(r, w.state(), p, Some(owner));
        let housing = economy::city_housing(r, w.state(), city);
        let mut ctx = EvalContext::for_city(owner, city);
        let percent = |s: &GameState| {
            modifiers::sum_yields(
                r,
                s,
                TargetKind::City,
                Channel::LocalYieldPercent,
                &EvalContext::for_city(owner, city),
            )
        };
        let previous = percent(w.state());
        w.set_improvement(p, industry);
        assert_eq!(
            economy::plot_yields(r, w.state(), p, Some(owner)),
            base + Yields::whole(2, 2, 1, 0, 0, 0)
        );
        assert_eq!(
            economy::city_housing(r, w.state(), city) - housing,
            if index == 1972 { 3 } else { 0 }
        );
        assert_eq!(
            percent(w.state()).gold - previous.gold,
            if matches!(index, 892 | 3908) { 25 } else { 0 }
        );
        assert_eq!(percent(w.state()).faith, previous.faith);
        // The submission has both sites intact with an unused Merchant.
        // Damage is a control to expose the XP2 Repair operation.
        if let Some((key, turn)) = match index {
            3234 => Some(("irene_of_athens", 118)),
            3908 => Some(("piero_de_bardi", 133)),
            _ => None,
        } {
            use crate::BuilderAction::{RemoveImprovement, RepairImprovement};
            use crate::economy::actions::{apply_builder_action, prepare_builder_action};
            let person = c6_rules::great_people::individuals()
                .find(|(_, d)| d.key == key)
                .unwrap()
                .0;
            let merchant = r.great_people_units[GreatPersonClass::Merchant as usize].unwrap();
            let unit = world::spawn_unit(r, &mut w, owner, merchant, p, None);
            w.edit_great_people(|g| {
                g.past.push(c6_state::great_people::Past {
                    person,
                    turn,
                    cost: 120,
                    recipient: Some((owner, unit)),
                })
            });
            let repair =
                |s: &GameState| prepare_builder_action(r, s, owner, unit, RepairImprovement);
            assert!(repair(w.state()).is_err());
            assert!(prepare_builder_action(r, w.state(), owner, unit, RemoveImprovement).is_err());
            w.damage_improvement_with_rules(r, p);
            assert_eq!(economy::plot_yields(r, w.state(), p, Some(owner)), base);
            let rt = SimRuntime::rebuild(w.state());
            let plan = repair(w.state()).unwrap();
            apply_builder_action(r, &mut w, &rt, owner, plan);
            let u = w.state().units().get(unit).unwrap();
            assert!(u.movement.is_zero());
            assert_eq!((u.charges, u.build_charges(r)), (1, 1));
            assert_eq!(w.state().great_people().individual(unit), Some(person));
            assert!(!w.state().board().is_improvement_pillaged(p));
        }
        ctx.target_unit_kind = Some(ids.galley);
        assert_eq!(
            modifiers::production_bonus_q8(r, w.state(), Channel::UnitProductionPercent, &ctx),
            match index {
                788 => 76,
                3234 => 75,
                _ => 0,
            }
        );
        ctx.target_unit_kind = Some(ids.builder);
        assert_eq!(
            modifiers::production_bonus_q8(r, w.state(), Channel::UnitProductionPercent, &ctx),
            0
        );
    }
    crate::progression::great_people::settle_great_people(r, ids, &mut w, owner);
    assert_eq!(
        w.state().players().get(owner).unwrap().gp_earned[GreatPersonClass::Merchant as usize],
        500
    );
}

#[test]
fn gotm_218_industry_construction_and_transfer() {
    let (plain, _) = stock_rules();
    assert!(plain.industry.is_none());
    let (rules, ids) = enabled();
    let r = &*rules;
    let industry = r.industry.as_ref().unwrap();
    assert_eq!(industry.kind.index(), plain.improvements.len());
    assert_eq!(industry.effects.iter().flatten().count(), 28);
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let (owner, recipient) = (PlayerId::new(1), PlayerId::new(0));
    let found = |w: &mut c6_state::WorldMut<'_>, owner, plot| {
        lifecycle::apply_found_city(
            r,
            ids,
            w,
            owner,
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        )
    };
    found(&mut w, owner, 2482);
    found(&mut w, recipient, 3733);
    let city = found(&mut w, owner, 2057);
    let p = PlotId::new(1972);
    let other = PlotId::new(2058);
    let k = resource(r, "cocoa");
    w.set_feature(p, Feature::Rainforest);
    w.set_resource(p, k);
    w.set_improvement(p, ids.plantation);
    let site = |s: &GameState| economy::improvement_site(r, s, owner, p, industry.kind);
    let supply = |s: &GameState, player| {
        economy::luxuries::supply(r, s, s.players().get(player).unwrap(), k)
            .unwrap()
            .domestic
    };
    w.set_resource(other, k);
    w.set_improvement(other, ids.plantation);
    assert!(site(w.state()).is_err());
    let forecast = |s: &GameState, clearing| {
        economy::projected_improvement_site(r, s, owner, p, industry.kind, clearing, true)
    };
    assert!(forecast(w.state(), None).is_err());
    w.player_mut(owner).unwrap().complete_tech(ids.currency);
    let remove = Some(crate::BuilderAction::RemoveImprovement);
    assert_eq!(forecast(w.state(), None), Ok(p));
    assert!(forecast(w.state(), remove).is_err());
    let third = PlotId::new(2483);
    w.set_resource(third, k);
    w.set_improvement(third, ids.plantation);
    assert_eq!(forecast(w.state(), remove), Ok(p));
    w.set_improvement(third, c6_core::ImprovementKind::NONE);
    w.set_resource(third, ResourceKind::NONE);
    w.damage_improvement_with_rules(r, other);
    assert!(site(w.state()).is_err());
    w.set_improvement_pillaged(other, false);
    assert_eq!(site(w.state()), Ok(p));
    let unit = world::spawn_unit(r, &mut w, owner, ids.builder, p, None);
    assert_eq!(
        economy::can_build_improvement(r, w.state(), owner, unit, industry.kind),
        Ok(p)
    );
    economy::apply_build_improvement(r, ids, &mut w, unit, p, industry.kind);
    assert_eq!(supply(w.state(), owner), 2);
    assert_eq!(w.state().board().feature(p), Feature::Rainforest);
    assert!(economy::improvement_site(r, w.state(), owner, other, industry.kind).is_err());
    let growth = |s: &GameState, player| {
        modifiers::sum_i32(
            r,
            s,
            TargetKind::City,
            Channel::GrowthPercent,
            &EvalContext::for_city(player, city),
        )
    };
    let ticks = |s: &GameState| economy::other_growth_q8(r, s, s.cities().get(city).unwrap());
    assert_eq!(growth(w.state(), owner), 20);
    assert_eq!(ticks(w.state()), 51);
    w.damage_improvement_with_rules(r, p);
    assert_eq!(growth(w.state(), owner), 0);
    assert_eq!(ticks(w.state()), -1);
    w.damage_improvement_with_rules(r, p);
    assert_eq!(ticks(w.state()), -1);
    w.set_improvement_pillaged(p, false);
    assert_eq!(ticks(w.state()), 50);
    w.damage_improvement_with_rules(r, p);
    assert_eq!(ticks(w.state()), -2);
    assert_eq!(supply(w.state(), owner), 1);
    lifecycle::ownership::transfer(r, &mut w, city, recipient, 50);
    assert!(w.state().board().is_improvement_pillaged(p));
    assert_eq!(growth(w.state(), recipient), 0);
    // Transfer rebuilds the site intact before replaying its pillage.
    assert_eq!(ticks(w.state()), -1);
    w.set_improvement_pillaged(p, false);
    assert_eq!(growth(w.state(), recipient), 20);
    assert_eq!(supply(w.state(), recipient), 2);
    assert_eq!(supply(w.state(), owner), 0);
    let duplicate = PlotId::new(2483);
    w.set_resource(duplicate, k);
    w.set_improvement(duplicate, industry.kind);
    lifecycle::ownership::transfer(r, &mut w, city, owner, 50);
    assert_eq!(w.state().board().improvement(p), None);
    assert_eq!(
        w.state().board().improvement(duplicate),
        Some(industry.kind)
    );
}

#[test]
fn industry_mode_and_water_site() {
    let (base, _) = c6_rules::catalog::build_stock_rules_with_content(Content {
        monopolies: true,
        ..Default::default()
    });
    assert!(base.industry.as_ref().unwrap().effects[resource(&base, "honey").index()].is_none());
    let (r, ids) = enabled();
    let industry = r.industry.as_ref().unwrap().kind;
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let owner = PlayerId::new(0);
    let found = |w: &mut c6_state::WorldMut<'_>, n| {
        lifecycle::apply_found_city(
            &r,
            ids,
            w,
            owner,
            UnitId::NONE,
            PlotId::new(n),
            String::new(),
        )
    };
    let city = found(&mut w, 3733);
    let target = found(&mut w, 3737);
    let p = PlotId::new(3735);
    w.claim_plot_for_city(city, p);
    w.player_mut(owner).unwrap().complete_tech(ids.currency);
    for site in [p, PlotId::new(3734)] {
        w.set_terrain(site, Terrain::Coast, false);
        w.set_resource(site, resource(&r, "pearls"));
        w.set_improvement(site, ids.fishing_boats);
    }
    let swappable = |s: &GameState| economy::citizens::swap(&r, s, owner, target, p).is_some();
    assert!(swappable(w.state()));
    assert_eq!(
        economy::improvement_site(&r, w.state(), owner, p, industry),
        Ok(p)
    );
    w.set_improvement(p, industry);
    assert!(!swappable(w.state()));
    let ctx = EvalContext::for_city(owner, city);
    let faith = |s: &GameState| {
        modifiers::sum_yields(&r, s, TargetKind::City, Channel::LocalYieldPercent, &ctx).faith
    };
    assert_eq!(faith(w.state()), 25);
    w.damage_improvement_with_rules(&r, p);
    assert!(!swappable(w.state()));
    assert_eq!(faith(w.state()), 0);
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_industry_foreign_sites() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = enabled();
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let owner = PlayerId::new(1);
    // The map gives foreign seats but no purchased-city IDs. Use one
    // controlled city for the modifier check, one deposit at a time.
    let city = lifecycle::apply_found_city(
        &r,
        ids,
        &mut w,
        owner,
        UnitId::NONE,
        PlotId::new(2482),
        String::new(),
    );
    let p = PlotId::new(2483);
    let mut ctx = EvalContext::for_city(owner, city);
    ctx.target_unit_kind = Some(ids.builder);
    for (i, key, seat, pillaged) in [
        (567, "furs", 7, false),
        (1024, "tea", 4, true),
        (1153, "mercury", 7, false),
    ] {
        let row = &d["end"]["plots"][i as usize];
        assert_eq!(row["im"], "IMPROVEMENT_INDUSTRY");
        assert_eq!(row["saved_owner"], seat);
        assert_eq!(row["r"], format!("RESOURCE_{}", key.to_uppercase()));
        assert_eq!(row["p"], pillaged);
        w.set_resource(p, resource(&r, key));
        w.set_improvement(p, r.industry.as_ref().unwrap().kind);
        if pillaged {
            w.damage_improvement_with_rules(&r, p);
        }
        assert_eq!(
            modifiers::production_bonus_q8(&r, w.state(), Channel::UnitProductionPercent, &ctx),
            if i == 567 { 76 } else { 0 }
        );
        assert_eq!(
            modifiers::sum_yields(
                &r,
                w.state(),
                TargetKind::City,
                Channel::LocalYieldPercent,
                &ctx
            )
            .science,
            if i == 1153 { 15 } else { 0 }
        );
        w.set_improvement(p, c6_core::ImprovementKind::NONE);
    }
}

#[test]
fn gotm_218_merchant_repairs_use_build_charges_independently_of_activations() {
    use crate::BuilderAction::{CleanFallout, RemoveImprovement, RepairImprovement};
    use crate::economy::actions::{apply_builder_action, prepare_builder_action};
    for (r, ids) in [enabled(), (stock_rules().0.clone(), stock_rules().1)] {
        let mut s = world_for_pair();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let owner = PlayerId::new(0);
        let p = PlotId::new(3908);
        lifecycle::apply_found_city(
            &r,
            ids,
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(3824),
            String::new(),
        );
        w.set_improvement(p, ids.mine);
        w.damage_improvement_with_rules(&r, p);
        let merchant = r.great_people_units[GreatPersonClass::Merchant as usize].unwrap();
        let unit = world::spawn_unit(&r, &mut w, owner, merchant, p, None);
        // Crassus has three activations. Even after one is used, Repair
        // has no HasUsedActionCharges test like new construction does.
        w.edit_unit(unit, |u| u.charges = 2);
        let action = |s: &GameState, a| prepare_builder_action(&r, s, owner, unit, a);
        assert!(action(w.state(), RemoveImprovement).is_err());
        w.set_fallout(p, 2);
        assert!(action(w.state(), CleanFallout).is_err());
        w.set_fallout(p, 0);
        w.set_route(p, c6_core::RouteTier::Ancient);
        w.set_route_pillaged(p, true);
        assert!(economy::routes::repair(&r, w.state(), owner, unit).is_none());
        let plan = action(w.state(), RepairImprovement);
        assert_eq!(plan.is_ok(), r.industry.is_some());
        if let Ok(plan) = plan {
            let rt = SimRuntime::rebuild(w.state());
            apply_builder_action(&r, &mut w, &rt, owner, plan);
            let u = w.state().units().get(unit).unwrap();
            assert_eq!((u.charges, u.build_charges(&r)), (2, 1));
            assert!(w.state().board().is_route_pillaged(p));
            assert!(!w.state().board().is_improvement_pillaged(p));
        }
    }
}

mod corporations;
mod monopolies;

#[test]
fn gotm_218_local_unit_production_after_site_loss() {
    use c6_state::{ProductionItem, ProductionOrder};
    let (r, i) = enabled();
    let mode = r.industry.as_ref().unwrap();
    let mut state = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    // Furs at 567 are foreign. Supply a controlled second city for that effect.
    let [tobacco, furs] = [3234, 567].map(PlotId::new);
    let [home, other] =
        [(3319, tobacco, "tobacco"), (568, furs, "furs")].map(|(center, site, key)| {
            let city = lifecycle::apply_found_city(
                &r,
                i,
                &mut w,
                a,
                UnitId::NONE,
                PlotId::new(center),
                String::new(),
            );
            w.claim_plot_for_city(city, site);
            w.set_resource(site, resource(&r, key));
            w.set_improvement(site, mode.kind);
            city
        });
    let check = |s: &GameState, city, military, civilian| {
        let mut ctx = EvalContext::for_city(s.cities().get(city).unwrap().owner, city);
        for (kind, ticks) in [
            (i.warrior, military),
            (i.battering_ram, military),
            (i.builder, civilian),
            (i.settler, civilian),
            (i.trader, civilian),
            (i.missionary, 0),
        ] {
            ctx.target_unit_kind = Some(kind);
            assert_eq!(
                modifiers::production_bonus_q8(&r, s, Channel::UnitProductionPercent, &ctx),
                ticks,
                "{city:?} {kind:?}"
            );
        }
    };
    check(w.state(), home, 76, 0);
    check(w.state(), other, 0, 76);
    w.remove_improvement(&r, furs);
    for _ in 0..2 {
        w.damage_improvement_with_rules(&r, tobacco);
    }
    let mut state: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = state.world_mut(&mut log);
    check(w.state(), home, -1, 0);
    check(w.state(), other, 0, -1);

    // The Warrior costs 40. A base rate of 20 now needs three turns.
    let item = ProductionItem::Unit(i.warrior);
    let c = w.state().cities().get(home).unwrap();
    let cost = economy::city_production_cost_hundredths(&r, w.state(), c, item);
    assert_eq!(cost, 4000);
    assert_eq!(
        economy::production_turns(&r, w.state(), c, item, 2000),
        Some(3)
    );
    economy::queue::place_order(
        &r,
        &mut w,
        home,
        ProductionOrder {
            item,
            cost,
            progress: 0,
            fraction: 0,
        },
        false,
    );
    let rt = SimRuntime::rebuild(w.state());
    economy::credit_production(&r, &mut w, &rt, home, 100);
    let order = w
        .state()
        .cities()
        .get(home)
        .unwrap()
        .active_order()
        .unwrap();
    assert_eq!(order.progress * 64 + i32::from(order.fraction), 255 * 25);
    w.set_improvement_pillaged(tobacco, false);
    check(w.state(), home, 75, 0);
    w.build_improvement(&r, tobacco, mode.corporation, Some(a));
    check(w.state(), home, 151, 0);
    w.damage_improvement_with_rules(&r, tobacco);
    check(w.state(), home, -3, 0);
    lifecycle::ownership::transfer(&r, &mut w, home, b, 50);
    check(w.state(), home, -1, 0);
    w.set_improvement_pillaged(tobacco, false);
    check(w.state(), home, 152, 0);
    check(w.state(), other, 0, -1);
}
