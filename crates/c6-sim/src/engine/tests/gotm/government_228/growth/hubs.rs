//! Conditional continuation. The save dates neither the worker orders nor
//! the luxury sources. Use the opening terrain and surviving improvements.
use super::*;
#[path = "reservations.rs"]
mod reservations;
use crate::{BuilderAction, Command, GameEvent, UnitOrder};
use c6_rules::{GovernorKind::Pingala, GovernorPromotion::Connoisseur};
use c6_state::delta::BuilderChange;

fn readings(d: &Value, s: &GameState, ids: &[CityId]) {
    let (r, i) = stock_rules();
    let turn = s.turn();
    let t = turn.to_string();
    let budget = economy::treasury::budget(r, i, s, PlayerId::new(0), |id, y| {
        let j = ids.iter().position(|&c| c == id).unwrap();
        let c = s.cities().get(id).unwrap();
        let e = report(d, &d["cities"][j]);
        assert_eq!(
            c.population, e["Population"][&t],
            "T{turn} {:?} {:?}",
            c.plot, c.worked_plots
        );
        assert_eq!(
            c.luxury_amenities,
            match turn {
                51 => 0,
                52..=54 => 1,
                55..=64 => 2,
                65..=71 => 4,
                78 => [3, 5, 4, 5, 3][j],
                _ => 5,
            }
        );
        for (k, amount) in [
            ("Food", y.food_q8),
            ("Gold", y.income.gold),
            ("Science", y.income.science),
            ("Culture", y.income.culture),
            ("Faith", y.income.faith),
        ] {
            assert_eq!(
                amount / 256,
                e[k][&t],
                "T{turn} {:?} {k} {:?}",
                c.plot,
                c.worked_plots
            );
        }
        let production = if j == 0 && turn < 63 {
            // The earlier capital orders remain unknown.
            i64::from(economy::production_yield(
                r,
                s,
                id,
                ProductionItem::Unit(i.warrior),
            )) / 100
        } else {
            y.production_q8 / 256
        };
        assert_eq!(production, e["Production"][&t], "T{turn} {:?}", c.plot);
    });
    for (key, value) in [
        ("SCIENCEPERTURN", budget.total.science),
        ("CULTURE", budget.total.culture),
    ] {
        assert_eq!(
            value,
            (d["graphs"][key][turn as usize - 1][1].as_f64().unwrap() * 256.) as i64,
            "{key} T{turn}"
        );
    }
}

fn marsh(d: &Value, w: &mut WorldMut<'_>, second: CityId) -> GameState {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    // A possible Food credit on the future Campus site. Its absence at
    // submission could also be explained by district placement alone.
    let plot = PlotId::new(2742);
    assert_eq!(d["start"]["plots"][2742]["f"], "FEATURE_MARSH");
    let district = &d["cities"][1]["districts"][1];
    assert_eq!(district["type"], "DISTRICT_CAMPUS");
    assert_eq!(district["plot"], plot.index());
    assert_eq!(
        w.state().players().get(actor).unwrap().techs.count(),
        d["turns"][54]["techs"]
    );
    let c = w.state().cities().get(second).unwrap();
    assert_eq!((c.population, c.food_stored), (3, 1000));
    let jobs = c.worked_plots.clone();
    let builder = crate::world::spawn_unit(r, w, actor, i.builder, plot, None);
    let action = BuilderAction::RemoveFeature;
    let plan =
        economy::actions::prepare_builder_action(r, w.state(), actor, builder, action).unwrap();
    assert_eq!((plan.city, plan.yields.food), (second, 4100));
    let mut sim = crate::Simulator::from_snapshot(w.state().clone());
    let events = sim
        .execute(
            actor,
            Command::Unit(UnitOrder::BuilderAction { builder, action }),
        )
        .unwrap()
        .events;
    let operation = events
        .iter()
        .position(|e| {
            matches!(e, GameEvent::Builder(row)
            if row.unit == builder && row.change == BuilderChange::RemoveFeature { plot })
        })
        .unwrap();
    let growth = events
        .iter()
        .position(|e| {
            matches!(e, GameEvent::CityPopulation(row)
            if row.city == second && row.population == 4)
        })
        .unwrap();
    let spent = events.iter().position(|e| {
        matches!(e, GameEvent::Builder(row)
            if row.unit == builder && row.change == BuilderChange::Charges { previous: 3, remaining: 2 })
    }).unwrap();
    assert!(operation < growth && growth < spent);
    let after = sim.state().cities().get(second).unwrap();
    assert_eq!((after.population, after.food_stored), (4, 1800));
    assert!(jobs.iter().all(|p| after.worked_plots.contains(p)));
    assert!(after.worked_plots.contains(&PlotId::new(2825)));
    sim.snapshot()
}

pub(super) fn advance(d: &Value, s: &GameState, capital: CityId, second: CityId, trader: UnitId) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut state = s.clone();
    let third = s.city_at_plot(PlotId::new(2905)).unwrap().0;
    let ids = [capital, second, third];
    assert_eq!(
        report(d, &d["cities"][0])["BuildingsBuiltByType"]["BUILDING_WATER_MILL"],
        1
    );
    let hall = r
        .buildings
        .iter()
        .find(|b| b.key == "gov_wide")
        .unwrap()
        .kind;
    let mut merchant = None;
    for turn in 50..=77 {
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.set_turn(turn);
        if turn > 50 {
            readings(
                d,
                w.state(),
                &w.state().players().get(actor).unwrap().cities,
            );
        }
        if turn == 64 {
            // The graph precedes this activation. Let the T34 Cocoa
            // export expire after tax and before production.
            assert!(diplomacy::deals::after_tax(r, &mut w, &mut Vec::new()));
            assert_eq!(w.state().cities().get(capital).unwrap().luxury_amenities, 3);
            assert_eq!(economy::city_net_amenities(r, w.state(), capital), 2);
            // Cocoa alone leaves the capital Content. Supply access to
            // another luxury. Neither type nor source is known.
            let coffee = r.resources.iter().find(|k| k.key == "coffee").unwrap().kind;
            w.player_mut(actor)
                .unwrap()
                .free_luxuries_mut()
                .push((coffee, 1));
            economy::allocate_luxuries(r, &mut w, actor);
            assert_eq!(economy::city_net_amenities(r, w.state(), capital), 3);
        }
        if turn == 65 {
            // The title is dated, its use is not.
            assert!(
                d["graphs"]["GOVERNORTITLES"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|x| x[0] == turn)
            );
            w.player_mut(actor).unwrap().set_governor_titles(1);
            w.promote_governor(actor, c6_rules::GovernorPromotion::Researcher);
        }
        // Player::TurnManager applies Culture between the opening sample and
        // each city's growth. Policy and worker orders come after activation.
        if turn == 76 {
            assert_eq!(d["turns"][76]["civics"], 10);
            let city = w.state().city_at_plot(PlotId::new(2916)).unwrap().0;
            let growth = |s: &GameState| economy::growth_forecast(r, s, city).unwrap();
            assert_eq!(growth(w.state()).change_q8, 5 * 140);
            let feudalism = r.civics.iter().find(|d| d.key == "feudalism").unwrap().kind;
            crate::progression::grant_civic(r, &mut w, actor, feudalism);
            assert_eq!(growth(w.state()).change_q8, 6 * 140);
        }
        if turn == 77 {
            let drama = r
                .civics
                .iter()
                .find(|d| d.key == "drama_and_poetry")
                .unwrap()
                .kind;
            crate::progression::grant_civic(r, &mut w, actor, drama);
        }
        for id in w.state().players().get(actor).unwrap().cities.clone() {
            let y = economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), id);
            let rt = SimRuntime::rebuild(w.state());
            let step = economy::settle_opening(r, &mut w, &rt, id, y).unwrap();
            assert_eq!(
                step.completed,
                match (turn, id == capital) {
                    (65 | 73, true) => Some(ProductionItem::Unit(i.settler)),
                    (69, true) => Some(ProductionItem::Building(i.water_mill)),
                    _ => None,
                },
                "T{turn} {id:?}"
            );
            if turn == 65 && id == capital {
                economy::citizens::lock(r, &mut w, id, PlotId::new(2913), 0);
                order(&mut w, id, ProductionItem::Building(i.water_mill));
            }
            if matches!(turn, 69 | 73) && id == capital {
                order(&mut w, id, ProductionItem::Unit(i.settler));
            }
        }
        if turn == 50 {
            w.assign_governor(actor, Pingala, capital);
            w.player_mut(actor).unwrap().insert_tech(i.wheel);
        } else {
            w.advance_governors(actor);
        }
        if let Some(key) = match turn {
            53 => Some("masonry"),
            58 => Some("horseback_riding"),
            59 => Some("astrology"),
            64 => Some("iron_working"),
            70 => Some("construction"),
            73 => Some("engineering"),
            _ => None,
        } {
            let tech = r.techs.iter().find(|t| t.key == key).unwrap().kind;
            w.player_mut(actor).unwrap().insert_tech(tech);
        }
        // Supply individual locks only where the automatic jobs diverge.
        if let Some((id, q)) = match turn {
            50 => Some((capital, 2829)),
            56 => Some((third, 2988)),
            58 => Some((capital, 2996)),
            61 => Some((capital, 2913)),
            _ => None,
        } {
            let plot = PlotId::new(q);
            assert_eq!(
                economy::citizens::next_lock(r, w.state(), actor, id, plot),
                Some(1)
            );
            economy::citizens::lock(r, &mut w, id, plot, 1);
        }
        economy::trade::settle_routes(r, &mut w, actor);
        if turn == 51 {
            assert_eq!(economy::trade::active_route_count(w.state(), actor), 0);
        }
        if turn == 76 {
            economy::citizens::lock(r, &mut w, third, PlotId::new(2988), 0);
            economy::citizens::lock(r, &mut w, third, PlotId::new(2737), 1);
            let mut p = w.player_mut(actor).unwrap();
            // T76 enactments. The rest of the loadout remains uncertain.
            p.active_policies_mut()
                .retain(|&k| r.policy(k).key != "diplomatic_league");
            for key in ["serfdom", "feudal_contract"] {
                let card = r.policies.iter().find(|k| k.key == key).unwrap().kind;
                p.active_policies_mut().push(card);
            }
        }
        if turn == 77 {
            let c = w.state().city_at_plot(PlotId::new(2916)).unwrap().1;
            assert_eq!((c.population, c.food_stored, c.food_fraction), (5, 12, 32));
            fifth(d, &mut w);
        }
        if turn == 52 || turn == 76 {
            w.edit_unit(trader, |u| {
                u.movement = c6_core::MovementPoints::from_whole(1)
            });
            let route = economy::trade::prepare_route(r, w.state(), actor, trader, second).unwrap();
            economy::trade::apply_establish_route(r, i, &mut w, route);
        }
        // Preserve the four jobs while adding Housing off the worked plots.
        if turn == 64 {
            for q in [2488, 2574, 2824, 2656] {
                economy::citizens::lock(r, &mut w, second, PlotId::new(q), 1);
            }
        }
        // Supply fresh Builders on site. Neither paths nor identities survive.
        for (date, q, kind, id) in [
            (51, 2991, i.plantation, third),
            (52, 2821, i.pasture, third),
            (52, 2574, i.quarry, second),
            (54, 2989, i.camp, third),
            (58, 2656, i.plantation, second),
            (64, 2657, i.farm, second),
            (64, 2487, i.farm, second),
        ] {
            if date != turn {
                continue;
            }
            let plot = PlotId::new(q);
            assert_eq!(
                d["end"]["plots"][plot.index()]["im"],
                format!(
                    "IMPROVEMENT_{}",
                    r.improvement(kind).key.to_ascii_uppercase()
                )
            );
            if w.state().board().city_owner(plot).is_none() {
                economy::borders::annex(r, &mut w, id, plot);
            }
            assert_eq!(w.state().board().city_owner(plot), Some(id));
            let unit = crate::world::spawn_unit(r, &mut w, actor, i.builder, plot, None);
            assert_eq!(
                economy::can_build_improvement(r, w.state(), actor, unit, kind),
                Ok(plot)
            );
            economy::apply_build_improvement(r, i, &mut w, unit, plot, kind);
        }
        if turn == 55 {
            state = marsh(d, &mut w, second);
            w = state.world_mut(&mut log);
        }
        if turn == 55 || turn == 60 {
            let j = if turn == 55 { 1 } else { 2 };
            assert_eq!(d["graphs"]["TOTALDISTRICTSBUILT"][j + 1][0], turn);
            let district = &d["cities"][j]["districts"][0];
            assert_eq!(district["type"], "DISTRICT_COMMERCIAL_HUB");
            let plot = PlotId::new(num(&district["plot"]));
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                &mut w,
                &rt,
                ids[j],
                ProductionItem::District {
                    kind: i.commercial_hub,
                    plot,
                },
            );
        }
        if let Some(building) = match turn {
            54 => Some(i.monument),
            59 => Some(i.market),
            62 => Some(hall),
            _ => None,
        } {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(r, &mut w, &rt, capital, ProductionItem::Building(building));
            if turn == 62 {
                w.promote_governor(actor, Connoisseur);
                settler_order(d, &mut w, capital);
            }
        }
        if turn == 64 {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(r, &mut w, &rt, second, ProductionItem::Building(i.market));
            let trader =
                crate::world::spawn_unit(r, &mut w, actor, i.trader, PlotId::new(2905), None);
            let mut rt = SimRuntime::rebuild(w.state());
            crate::visibility::refresh_all(r, &mut w, &mut rt);
            let route =
                economy::trade::prepare_route(r, w.state(), actor, trader, capital).unwrap();
            assert_eq!(route.origin, third);
            assert_eq!(economy::city_housing(r, w.state(), second), 6);
            economy::trade::apply_establish_route(r, i, &mut w, route);
        }
        if turn == 66 {
            reservations::reserve(d, &mut w, second, 7, i.campus);
        }
        if turn == 68 {
            merchant = Some(crassus(d, &mut w));
        }
        if turn == 69 {
            fourth(d, &mut w);
        }
        if turn == 71 {
            // Only the third city crosses a happiness threshold.
            let income = |s: &GameState| {
                economy::opening_yields(&mut modifiers::YieldBatch::new(r, s), third).income
            };
            let before = income(w.state());
            w.player_mut(actor)
                .unwrap()
                .free_luxuries_mut()
                .push((i.silk, 1));
            economy::allocate_luxuries(r, &mut w, actor);
            let after = income(w.state());
            assert_eq!(
                (
                    after.science - before.science,
                    after.culture - before.culture
                ),
                (51, 107)
            );
        }
        if matches!(turn, 72 | 73 | 75) {
            expansion(d, &mut w, capital, merchant.unwrap());
        }
        if turn == 70 {
            let plot = PlotId::new(2832);
            assert_eq!(
                d["end"]["plots"][plot.index()]["im"],
                "IMPROVEMENT_PLANTATION"
            );
            let center = PlotId::new(2916);
            let city = w.state().city_at_plot(center).unwrap().0;
            let builder = w
                .state()
                .units()
                .iter()
                .find(|(_, u)| u.plot == center && u.kind == i.builder)
                .unwrap()
                .0;
            w.move_unit(builder, plot);
            w.edit_unit(builder, |u| {
                u.movement = c6_core::MovementPoints::from_whole(1)
            });
            assert_eq!(
                economy::can_build_improvement(r, w.state(), actor, builder, i.plantation),
                Ok(plot)
            );
            economy::apply_build_improvement(r, i, &mut w, builder, plot, i.plantation);
            economy::citizens::lock(r, &mut w, city, PlotId::new(2917), 0);
            economy::citizens::lock(r, &mut w, city, plot, 1);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                &mut w,
                &rt,
                second,
                ProductionItem::Building(i.ancient_walls),
            );
        }
        if turn == 67 || turn == 68 {
            let target = if turn == 67 { third } else { second };
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(r, &mut w, &rt, target, ProductionItem::Building(i.monument));
            if turn == 67 {
                economy::citizens::lock(r, &mut w, second, PlotId::new(2825), 1);
            } else {
                let wheat = PlotId::new(2907);
                if w.state().board().city_owner(wheat).is_none() {
                    economy::borders::annex(r, &mut w, third, wheat);
                }
                economy::citizens::lock(r, &mut w, third, wheat, 1);
            }
        }
    }
}

// The submission dates the offer and recipient. Supply the point
// balance and placement independently of the missing recruitment orders.
fn crassus(d: &Value, w: &mut WorldMut<'_>) -> UnitId {
    use crate::progression::great_people as gp;
    use c6_rules::{GreatPersonClass::Merchant, great_people::individuals};
    let (r, _) = stock_rules();
    let actor = PlayerId::new(0);
    assert_eq!(d["graphs"]["GREATPEOPLEEARNED"][0][0], w.state().turn());
    let person = individuals()
        .find(|(_, d)| d.key == "marcus_licinius_crassus")
        .unwrap()
        .0;
    gp::initialize(r, w);
    w.edit_great_people(|g| {
        let offer = g.current[Merchant as usize].as_mut().unwrap();
        offer.person = person;
        offer.cost = 60;
    });
    w.change_person_points(actor, Merchant, 6000);
    let order = gp::Order::Recruit(person);
    gp::validate(r, w.state(), actor, order).unwrap();
    gp::apply(r, w, actor, order);
    w.state()
        .great_people()
        .past
        .last()
        .unwrap()
        .recipient
        .unwrap()
        .1
}

fn expansion(d: &Value, w: &mut WorldMut<'_>, capital: CityId, merchant: UnitId) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let turn = w.state().turn();
    let center = PlotId::new(2916);
    let city = w.state().city_at_plot(center).unwrap().0;
    if turn == 72 || turn == 75 {
        assert_eq!(
            w.state().players().get(actor).unwrap().techs.count(),
            d["turns"][turn as usize - 1]["techs"]
        );
        let (from, to, food, pop, job) = if turn == 72 {
            (2832, 2999, 5200, 2, 2917)
        } else {
            (2999, 2831, 5400, 4, 2918)
        };
        let plot = PlotId::new(to);
        assert_eq!(d["start"]["plots"][plot.index()]["f"], "FEATURE_MARSH");
        assert!(d["end"]["plots"][plot.index()]["f"].is_null());
        let builder = w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.plot == PlotId::new(from) && u.kind == i.builder)
            .unwrap()
            .0;
        w.move_unit(builder, plot);
        w.edit_unit(builder, |u| u.movement = c6_core::MovementPoints::ONE);
        let plan = economy::actions::prepare_builder_action(
            r,
            w.state(),
            actor,
            builder,
            BuilderAction::RemoveFeature,
        )
        .unwrap();
        assert_eq!((plan.city, plan.yields.food), (city, food));
        let rt = SimRuntime::rebuild(w.state());
        economy::actions::apply_builder_action(r, w, &rt, actor, plan);
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.population, pop);
        if turn == 72 {
            assert_eq!((c.food_stored, c.food_fraction), (2300, 0));
        }
        economy::citizens::lock(r, w, city, PlotId::new(job), 1);
        if turn == 75 {
            return;
        }
    }
    // Possible frontier claims by Crassus. Supply movement between uses.
    let tile = PlotId::new(if turn == 73 { 3002 } else { 2918 });
    assert_eq!(d["end"]["plots"][tile.index()]["oc"], d["cities"][3]["id"]);
    w.move_unit(merchant, tile);
    w.edit_unit(merchant, |u| {
        u.movement = c6_core::MovementPoints::ONE;
        u.has_moved = false;
        u.acted_this_turn = false;
    });
    let rt = SimRuntime::rebuild(w.state());
    let activation =
        crate::progression::great_people::actions::prepare(i, r, w.state(), &rt, actor, merchant)
            .unwrap_or_else(|| {
                panic!(
                    "T{turn} {tile:?} {:?} {:?}",
                    w.state().board().owner(tile),
                    w.state().cities().get(city).unwrap().territory
                )
            });
    let gold = w.state().players().get(actor).unwrap().gold;
    activation.apply(r, i, w, &rt, actor, &mut Vec::new());
    assert_eq!(w.state().board().city_owner(tile), Some(city));
    assert_eq!(w.state().players().get(actor).unwrap().gold, gold + 6000);
    let unit = w.state().units().get(merchant).unwrap();
    assert!(unit.has_moved && unit.movement.is_zero());
    if turn == 73 {
        economy::citizens::lock(r, w, city, tile, 1);
        let trader = crate::world::spawn_unit(r, w, actor, i.trader, center, None);
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_all(r, w, &mut rt);
        let route = economy::trade::prepare_route(r, w.state(), actor, trader, capital).unwrap();
        assert_eq!(route.origin, city);
        economy::trade::apply_establish_route(r, i, w, route);
    }
}

// The neighboring resource and the bare hill each give a point
// when improved. Only the hill preserves both Breathtaking bonuses.
fn settler_order(d: &Value, w: &mut WorldMut<'_>, capital: CityId) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let stone = PlotId::new(3080);
    let hill = PlotId::new(2996);
    let item = ProductionItem::Unit(i.settler);
    let improve = |w: &mut WorldMut<'_>, plot, improvement| {
        assert!(
            w.state()
                .cities()
                .get(capital)
                .unwrap()
                .worked_plots
                .contains(&plot)
        );
        let unit = crate::world::spawn_unit(r, w, actor, i.builder, plot, None);
        assert_eq!(
            economy::can_build_improvement(r, w.state(), actor, unit, improvement),
            Ok(plot)
        );
        economy::apply_build_improvement(r, i, w, unit, plot, improvement);
        assert_eq!(economy::production_yield(r, w.state(), capital, item), 2300);
    };
    let science = |s: &GameState| {
        economy::opening_yields(&mut modifiers::YieldBatch::new(r, s), capital)
            .income
            .science
            / 256
    };
    assert_eq!(economy::production_yield(r, w.state(), capital, item), 2200);
    assert_eq!(d["start"]["plots"][3080]["r"], "RESOURCE_STONE");
    let mut branch = w.state().clone();
    improve(&mut branch.world_mut(&mut DeltaLog::new()), stone, i.quarry);
    assert_eq!(crate::progression::parks::appeal(r, &branch, hill), 3);
    assert_eq!(science(&branch), 11);
    assert_eq!(d["end"]["plots"][2996]["im"], "IMPROVEMENT_FARM");
    improve(w, hill, i.mine);
    assert_eq!(crate::progression::parks::appeal(r, w.state(), stone), 4);
    assert_eq!(science(w.state()), 13);
    // Supply Colonization and discard credits from unknown orders.
    w.player_mut(actor)
        .unwrap()
        .active_policies_mut()
        .push(i.colonization);
    w.edit_city(capital, |c| {
        c.production_overflow = 0;
        c.overflow_fraction = 0;
    });
    order(w, capital, item);
    assert_eq!(
        w.state().cities().get(capital).unwrap().queue[0].cost,
        14000
    );
}

fn fourth(d: &Value, w: &mut WorldMut<'_>) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let row = &d["cities"][3];
    assert_eq!(row["founded"], w.state().turn());
    let plot = PlotId::new(num(&row["plot"]));
    let settler = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == i.settler)
        .unwrap()
        .0;
    w.move_unit(settler, plot);
    assert_eq!(
        crate::lifecycle::can_found_city(r, w.state(), actor, settler),
        Ok(plot)
    );
    assert_eq!(d["start"]["plots"][plot.index()]["r"], "RESOURCE_RICE");
    let city = crate::lifecycle::apply_found_city(r, i, w, actor, settler, plot, String::new());
    assert_eq!(w.state().cities().get(city).unwrap().luxury_amenities, 4);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, w, &rt, city, ProductionItem::Building(i.monument));
    reservations::reserve(d, w, city, 9, i.commercial_hub);
    let fissure = PlotId::new(2917);
    assert_eq!(
        economy::citizens::next_lock(r, w.state(), actor, city, fissure),
        Some(1)
    );
    economy::citizens::lock(r, w, city, fissure, 1);
    assert_eq!(
        w.state().cities().get(city).unwrap().population,
        report(d, row)["Population"]["70"]
    );
    assert!(
        w.state()
            .units()
            .iter()
            .any(|(_, u)| u.owner == actor && u.kind == i.builder && u.plot == plot)
    );
}

#[test]
fn ancestral_hall_grants_the_builder_before_the_settler_is_consumed() {
    use c6_state::Delta;
    let (r, i) = stock_rules();
    let (mut s, actor, capital) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let hall = r
        .buildings
        .iter()
        .find(|b| b.key == "gov_wide")
        .unwrap()
        .kind;
    economy::create_building(r, &mut w, capital, hall);
    let plot = PlotId::new(0);
    let settler = crate::world::spawn_unit(r, &mut w, actor, i.settler, plot, None);
    let city =
        crate::lifecycle::apply_found_city(r, i, &mut w, actor, settler, plot, String::new());
    let deltas = log.entries();
    let created = deltas
        .iter()
        .position(|e| matches!(e,Delta::CityFounded{id,..} if *id==city))
        .unwrap();
    let grant = deltas
        .iter()
        .position(|e| {
            let Delta::UnitSpawned { id, .. } = e else {
                return false;
            };
            s.units()
                .get(*id)
                .is_some_and(|u| u.kind == i.builder && u.plot == plot)
        })
        .unwrap();
    let spent = deltas
        .iter()
        .position(|e| matches!(e,Delta::UnitRemoved{id,..} if *id==settler))
        .unwrap();
    assert!(created < grant && grant < spent);
}

#[test]
fn center_resources_distribute_luxuries_before_the_first_citizen() {
    let (r, i) = stock_rules();
    let (mut s, actor, home) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let found = |w: &mut WorldMut<'_>, q| {
        let plot = PlotId::new(q);
        let settler = crate::world::spawn_unit(r, w, actor, i.settler, plot, None);
        crate::lifecycle::apply_found_city(r, i, w, actor, settler, plot, String::new())
    };
    w.player_mut(actor)
        .unwrap()
        .free_luxuries_mut()
        .push((i.silk, 1));
    economy::allocate_luxuries(r, &mut w, actor);
    for resource in [None, Some(i.horses), Some(i.stone), Some(i.silk)] {
        let mut branch = w.state().clone();
        let mut branch_log = DeltaLog::new();
        let mut w = branch.world_mut(&mut branch_log);
        if let Some(k) = resource {
            w.set_resource(PlotId::new(0), k);
        }
        let city = found(&mut w, 0);
        assert_eq!(
            w.state().cities().get(city).unwrap().luxury_amenities,
            i16::from(matches!(resource,Some(k) if k==i.silk || k==i.stone))
        );
    }
    // One copy covers four cities. The Palace offsets the capital's
    // demand. At zero demand the fifth city loses the tie on slot order.
    w.edit_city(home, |c| c.population = 3);
    for q in [0, 8, 72] {
        found(&mut w, q);
    }
    w.set_resource(PlotId::new(80), i.stone);
    let fifth = found(&mut w, 80);
    let grants =
        |s: &GameState| [home, fifth].map(|id| s.cities().get(id).unwrap().luxury_amenities);
    assert_eq!(grants(w.state()), [1, 0]);
    economy::allocate_luxuries(r, &mut w, actor);
    assert_eq!(grants(w.state()), [0, 1]);
}

#[test]
fn founding_on_a_working_quarry_reconnects_the_same_stone() {
    let (r, i) = stock_rules();
    let (mut s, actor, home) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let site = PlotId::new(0);
    w.claim_plot_for_city(home, site);
    w.set_resource(site, i.stone);
    w.set_improvement(site, i.quarry);
    w.player_mut(actor)
        .unwrap()
        .free_luxuries_mut()
        .push((i.silk, 1));
    economy::allocate_luxuries(r, &mut w, actor);
    let before = w
        .state()
        .players()
        .get(actor)
        .unwrap()
        .allocation_resources
        .clone();
    let settler = crate::world::spawn_unit(r, &mut w, actor, i.settler, site, None);
    let city =
        crate::lifecycle::apply_found_city(r, i, &mut w, actor, settler, site, String::new());
    assert_eq!(
        w.state().players().get(actor).unwrap().allocation_resources,
        before
    );
    assert_eq!(w.state().cities().get(city).unwrap().luxury_amenities, 1);
}

// Compare population and yields before any T78 orders or completions.
fn fifth(d: &Value, w: &mut WorldMut<'_>) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let row = &d["cities"][4];
    let e = report(d, row);
    assert_eq!(row["founded"], w.state().turn());
    let plot = PlotId::new(num(&row["plot"]));
    let settler = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == i.settler)
        .unwrap()
        .0;
    w.move_unit(settler, plot);
    assert_eq!(
        crate::lifecycle::can_found_city(r, w.state(), actor, settler),
        Ok(plot)
    );
    let city = crate::lifecycle::apply_found_city(r, i, w, actor, settler, plot, String::new());
    let (builder, u) = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.plot == plot && u.kind == i.builder)
        .unwrap();
    assert_eq!(u.charges, 5);
    assert_eq!(w.state().cities().get(city).unwrap().luxury_amenities, 0);
    assert_eq!(e["DistrictsConstructed"]["78"], 2);
    let site = &row["districts"][0];
    assert_eq!(site["type"], "DISTRICT_COMMERCIAL_HUB");
    assert_eq!(crate::progression::parks::appeal(r, w.state(), plot), 3);
    order(
        w,
        city,
        ProductionItem::District {
            kind: i.commercial_hub,
            plot: PlotId::new(num(&site["plot"])),
        },
    );
    assert_eq!(crate::progression::parks::appeal(r, w.state(), plot), 4);
    reservations::quote(d, w.state(), city, 11);
    // A possible resource refresh after founding. No source is dated.
    economy::allocate_luxuries(r, w, actor);
    let allocations: Vec<_> = w
        .state()
        .players()
        .get(actor)
        .unwrap()
        .cities
        .iter()
        .map(|&id| w.state().cities().get(id).unwrap().luxury_amenities)
        .collect();
    assert_eq!(allocations, [3, 5, 4, 5, 3]);
    w.set_turn(78);
    let cities = w.state().players().get(actor).unwrap().cities.clone();
    readings(d, w.state(), &cities);
    reservations::completion(d, w.state(), &cities);
    crate::progression::grant_technology(r, w, actor, i.mathematics);
    // Keep the invalid continuous-queue hypothesis out of subsequent samples.
    let mut trial = w.state().clone();
    let mut log = DeltaLog::new();
    let mut alt = trial.world_mut(&mut log);
    let capital = cities[0];
    let rt = SimRuntime::rebuild(alt.state());
    assert_eq!(
        economy::settle_city_activation(r, &mut alt, &rt, capital),
        Some(ProductionItem::Unit(i.settler))
    );
    assert_eq!(d["opening_settlers"][4], 82);
    assert_eq!(d["cities"][0]["plot"], 2912);
    assert_eq!(report(d, &d["cities"][0])["Population"]["79"], 6);
    assert!(alt.state().cities().get(capital).unwrap().population < 6);

    let mill = PlotId::new(2662);
    assert_eq!(
        d["end"]["plots"][mill.index()]["im"],
        "IMPROVEMENT_LUMBER_MILL"
    );
    for turn in 78..=80 {
        w.set_turn(turn);
        let t = turn.to_string();
        let c = w.state().cities().get(city).unwrap();
        let y = economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), city);
        assert_eq!(c.worked_plots, [mill]);
        assert_eq!(c.luxury_amenities, 3);
        assert_eq!(c.population, e["Population"][&t]);
        for (key, v) in [
            ("Food", y.food_q8),
            ("Production", y.production_q8),
            ("Gold", y.income.gold),
            ("Faith", y.income.faith),
            ("Science", y.income.science),
            ("Culture", y.income.culture),
        ] {
            assert_eq!(v / 256, e[key][&t], "{key} T{turn}");
        }
        let rt = SimRuntime::rebuild(w.state());
        economy::settle_opening(r, w, &rt, city, y).unwrap();
        if turn == 78 {
            w.move_unit(builder, mill);
            w.edit_unit(builder, |u| u.movement = c6_core::MovementPoints::ONE);
            assert_eq!(
                economy::can_build_improvement(r, w.state(), actor, builder, i.lumber_mill),
                Ok(mill)
            );
            economy::apply_build_improvement(r, i, w, builder, mill, i.lumber_mill);
        }
    }
    // Ordinary growth cannot account for the extra citizen. Neither
    // missing Rainforest nor Marsh dates a harvest.
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.population, 1);
    assert_eq!(e["Population"]["81"], 2);
    reservations::fifth_growth(d, w.state(), city, builder);
}

#[test]
fn feudalism_completed_in_do_culture_feeds_the_same_city_activation() {
    let (r, i) = stock_rules();
    let (mut s, actor, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let center = PlotId::new(0);
    let settler = crate::world::spawn_unit(r, &mut w, actor, i.settler, center, None);
    let city =
        crate::lifecycle::apply_found_city(r, i, &mut w, actor, settler, center, String::new());
    let plot = PlotId::new(1);
    w.set_resource(plot, i.silk);
    w.set_improvement(plot, i.plantation);
    w.player_mut(actor).unwrap().insert_tech(i.irrigation);
    economy::allocate_luxuries(r, &mut w, actor);
    economy::citizens::lock(r, &mut w, city, plot, 1);
    w.edit_city(city, |c| c.food_stored = 1350);
    let civic = r.civics.iter().find(|d| d.key == "feudalism").unwrap().kind;
    let mut p = w.player_mut(actor).unwrap();
    p.set_current_civic(Some(civic));
    p.set_culture_overflow(100000);
    assert_eq!(economy::city_housing(r, w.state(), city), 2);
    assert_eq!(
        economy::growth_forecast(r, w.state(), city)
            .unwrap()
            .change_q8,
        256
    );
    let mut roster = Vec::new();
    let mut events = Vec::new();
    crate::engine::opening_income(
        r,
        i,
        &mut w,
        actor,
        &mut roster,
        &mut events,
        crate::engine::IncomeScope::Live,
    );
    assert!(events.iter().any(|e| matches!(e, GameEvent::CivicCompleted { player, civic: k } if *player == actor && *k == civic)));
    let output = roster.into_iter().find(|(id, _)| *id == city).unwrap().1;
    let rt = SimRuntime::rebuild(w.state());
    let step = economy::settle_opening(r, &mut w, &rt, city, output).unwrap();
    assert_eq!(step.food_change_q8, 384);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!((c.population, c.food_stored, c.food_fraction), (2, 0, 0));
}
