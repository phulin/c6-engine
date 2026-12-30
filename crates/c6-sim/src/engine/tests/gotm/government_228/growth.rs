//! Growth samples precede the corresponding city activation.
use super::*;
use crate::SimRuntime;
use crate::WorldMut;
use c6_core::CityId;
use c6_core::{
    BuildingKind, CivicKind, DistrictKind, GovernmentKind, ImprovementKind, PolicyKind,
    ResourceKind, TechKind, UnitKind,
};
#[path = "growth/hubs.rs"]
mod hubs;
#[path = "growth/iron.rs"]
mod iron;

pub(super) fn capital(d: &Value, w: &mut WorldMut<'_>, city: CityId, turn: usize) {
    let r = stock_rules();
    w.set_turn(turn as u32);
    let t = turn.to_string();
    let e = report(d, &d["cities"][0]);
    // Candidate orders only. Preserve all production and the Slinger account.
    let actor = PlayerId::new(0);
    let settler = ProductionItem::Unit(UnitKind::Settler);
    let scout = ProductionItem::Unit(UnitKind::Scout);
    let warrior = ProductionItem::Unit(UnitKind::Warrior);
    let trader = ProductionItem::Unit(UnitKind::Trader);
    match turn {
        3 => order(w, city, ProductionItem::Unit(UnitKind::Slinger)),
        7 => {
            let c = w.state().cities().get(city).unwrap();
            assert_eq!(c.queue[0].progress, 2400);
            economy::can_produce(r, w.state(), city, scout).unwrap();
            let cost = economy::city_production_cost_hundredths(r, w.state(), c, scout);
            economy::queue::place_order(
                w,
                city,
                crate::state::ProductionOrder {
                    item: scout,
                    cost,
                    progress: 0,
                    fraction: 0,
                },
                false,
            );
        }
        12 => order(w, city, warrior),
        16 => {
            order(w, city, settler);
            let c = w.state().cities().get(city).unwrap();
            assert_eq!((c.queue[0].cost, c.production_overflow), (8000, 400));
        }
        24 => {
            order(w, city, trader);
            let c = w.state().cities().get(city).unwrap();
            assert_eq!((c.queue[0].cost, c.production_overflow), (4300, 400));
            // Repeat the previous zero-carry assumption separately.
            let mut branch = w.state().clone();
            let mut context = crate::SimRuntime::setup();
            let mut test = branch.world_mut(&mut context);
            test.edit_city(city, |c| c.production_overflow = 0);
            for t in 24..=27 {
                test.set_turn(t);
                if t == 27 {
                    crate::progression::grant_civic(&mut test, actor, CivicKind::Craftsmanship);
                }
                assert_eq!(economy::settle_city_activation(&mut test, city), None);
            }
            let q = test.state().cities().get(city).unwrap().queue[0];
            assert_eq!((q.progress, q.cost), (4000, 4400));
        }
        27 => {
            // The count is observed. Supply Craftsmanship as the third civic.
            assert_eq!(d["turns"][26]["civics"], 3);
            crate::progression::grant_civic(w, actor, CivicKind::Craftsmanship);
            let q = w.state().cities().get(city).unwrap().queue[0];
            assert_eq!((q.progress, q.cost), (3400, 4400));
        }
        _ => {}
    }
    let opening = economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), city);
    assert_eq!(opening.food_q8, 256 * i64::from(num(&e["Food"][&t])));
    let step = economy::settle_opening(w, city, opening, crate::Activation::Live).unwrap();
    assert_eq!(step.food_change_q8, if turn <= 8 { 512 } else { 768 });
    assert_eq!(
        step.completed,
        match turn {
            11 => Some(scout),
            15 => Some(warrior),
            23 => Some(settler),
            27 => Some(trader),
            _ => None,
        },
        "T{turn}"
    );
    if turn == 23 {
        let c = w.state().cities().get(city).unwrap();
        assert_eq!((c.population, c.food_stored, c.food_fraction), (3, 900, 0));
    }
    if turn == 8 {
        let site = &d["villages"][0];
        assert_eq!(site[0], turn);
        let q = num(&site[1]);
        assert_eq!(
            d["start"]["plots"][q as usize]["im"],
            "IMPROVEMENT_GOODY_HUT"
        );
        assert_eq!(d["turns"][turn - 1]["stats"]["GoodyHutsPopped"], 1);
        let hut = PlotId::new(q);
        let before = w.state().cities().get(city).unwrap();
        assert_eq!((before.population, before.food_stored), (1, 1200));
        // Neither the unit nor rolls are saved. Contact makes
        // Diplomacy eligible. Survivors is fifth of six at T8.
        w.place_village(hut);
        let unit = crate::world::spawn_unit(w, PlayerId::new(0), UnitKind::Warrior, hut, None);
        *w.gameplay_rng() = (0..1000)
            .map(c6_core::StockRng::from_seed)
            .find(|rng| {
                let mut rolls = *rng;
                (3200..4000).contains(&rolls.below(4800)) && rolls.below(75) < 40
            })
            .unwrap();
        assert!(crate::movement::villages::enter(w, hut, unit));
        let after = w.state().cities().get(city).unwrap();
        assert_eq!((after.population, after.food_stored), (2, 1200));
        // A single inferred lock keeps the three-Food tile through
        // the next expansion. The remaining jobs stay automatic.
        let bananas = PlotId::new(2826);
        let n =
            economy::citizens::next_lock(r, w.state(), PlayerId::new(0), city, bananas).unwrap();
        assert_eq!(n, 1);
        economy::citizens::lock(w, city, bananas, n);
    }
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.population, e["Population"][(turn + 1).to_string()]);
    if turn == 12 {
        assert_eq!((c.food_stored, c.food_fraction), (0, 0));
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with Growth records"]
fn gotm_228_growth_starvation_and_recovery() {
    let r = stock_rules();
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let mut state = opening(&d, Leader::BullMoose);
    continents_228(&mut state);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let row = &d["cities"][11];
    assert_eq!(row["plot"], 4169);
    let e = report(&d, row);
    w.set_turn(2);
    crate::lifecycle::apply_found_city(
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(2912),
        String::new(),
    );
    w.set_turn(num(&row["founded"]));
    w.edit_age(actor, |a| {
        a.age = Age::Golden;
        a.dedications.insert(Dedication::HicSuntDracones as usize);
    });
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(4169),
        String::new(),
    );
    // One ordinary building from the first sample. Supply a Granary.
    assert_eq!(e["BuildingsConstructed"]["140"], 1);
    economy::create_building(&mut w, city, BuildingKind::Granary);
    assert_eq!(economy::city_housing(r, w.state(), city), 7);
    // DoCityGrowth checks the live amenities again after either population change.
    w.edit_city(city, |c| c.luxury_amenities = 2);
    for t in 140..=150 {
        w.set_turn(t);
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.population, e["Population"][t.to_string()]);
        let opening = economy::OpeningYields {
            food_q8: i64::from(num(&e["Food"][t.to_string()])) * 256,
            ..Default::default()
        };
        economy::settle_opening(&mut w, city, opening, crate::Activation::Live).unwrap();
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.food_stored, if t == 142 { 3200 } else { 0 });
        assert_eq!(c.population, e["Population"][(t + 1).to_string()]);
    }
    let n = w.state().cities().get(city).unwrap().growth_notices;
    assert_eq!(
        serde_json::json!([n.starvation, n.food_focus, n.housing, n.amenities]),
        row["growth"]["notices"]
    );
}

pub(super) fn balances(d: &Value, s: &GameState) {
    let r = stock_rules();
    let mut trial = s.clone();
    let mut context = crate::SimRuntime::setup();
    let mut w = trial.world_mut(&mut context);
    for row in d["cities"].as_array().unwrap() {
        let (id, c) = s.city_at_plot(PlotId::new(num(&row["plot"]))).unwrap();
        let growth = &row["growth"];
        let stored = i64::from(num(&growth["food"]));
        let threshold = i64::from(economy::food_threshold_hundredths(c.population)) * 256 / 100;
        assert!(stored < threshold);
        let ctx = EvalContext::for_city(c.owner, id);
        assert_eq!(
            modifiers::sum_i32(r, s, TargetKind::City, Channel::Housing, &ctx),
            growth["building_housing"],
            "{}",
            row["plot"]
        );
        let dates = &growth["notices"];
        let date = |i: usize| dates[i].as_u64().map(|n| n as u32);
        w.edit_city(id, |c| {
            c.food_stored = (stored * 25 / 64) as i32;
            c.food_fraction = (stored * 25 % 64) as u8;
            c.growth_notices = crate::state::entities::GrowthNotices {
                starvation: date(0),
                food_focus: date(1),
                housing: date(2),
                amenities: date(3),
            };
        });
        let opening = economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), id);
        let forecast = economy::growth_forecast(r, w.state(), id).unwrap();
        let housing = economy::city_housing(r, w.state(), id);
        let factor = match housing - i32::from(c.population) {
            2.. => 307,
            1 => 153,
            -4..=0 => 76,
            _ => 0,
        };
        let food = report(d, row)["Food"]["203"].as_i64().unwrap();
        assert_eq!(
            forecast.change_q8,
            (food - 2 * i64::from(c.population)) * factor,
            "{}",
            row["plot"]
        );
        // A projection only. Keep orders empty and hold the jobs and routes constant.
        w.set_turn(204);
        w.edit_city(id, |c| c.queue.clear());
        let step = economy::settle_opening(&mut w, id, opening, crate::Activation::Live).unwrap();
        assert_eq!(step.food_change_q8, forecast.change_q8);
        let next = w.state().cities().get(id).unwrap();
        assert_eq!(
            i64::from(next.food_stored) * 64 + i64::from(next.food_fraction),
            ((stored + forecast.change_q8) % threshold) * 25
        );
        assert_eq!(
            next.population,
            c.population + u16::from(stored + forecast.change_q8 >= threshold)
        );
    }
}

pub(super) fn borders(d: &Value, s: &GameState) {
    let r = stock_rules();
    let mut trial = s.clone();
    let mut context = crate::SimRuntime::setup();
    let mut w = trial.world_mut(&mut context);
    // Only the fact of ownership matters to the influence contest. Exclude
    // all other players' land with a single foreign city as a blocker.
    let blocker = s.city_at_plot(PlotId::new(2395)).unwrap().0;
    for (i, plot) in d["end"]["plots"].as_array().unwrap().iter().enumerate() {
        let q = PlotId::new(i as u32);
        if plot["saved_owner"].as_u64().is_some_and(|o| o != 0) {
            if s.board().owner(q).is_none() {
                w.claim_plot_for_city(blocker, q);
            }
        } else if plot["saved_owner"].is_null()
            && let Some(key) = plot["r"].as_str()
        {
            let res = r
                .resources
                .iter()
                .find(|v| v.key.eq_ignore_ascii_case(&key[9..]))
                .unwrap();
            w.set_resource(q, res.kind);
        }
    }
    let rows = d["cities"].as_array().unwrap();
    for row in rows {
        let center = num(&row["plot"]);
        let (id, c) = s.city_at_plot(PlotId::new(center)).unwrap();
        let meter = &row["border"];
        assert_eq!(c.plots_acquired, meter["acquired"], "{center}");
        assert_eq!(
            modifiers::sum_i32(
                r,
                s,
                TargetKind::City,
                Channel::BorderGrowthPercent,
                &EvalContext::for_city(c.owner, id)
            ),
            meter["bonus"]
        );
        let preview = meter["preview"].as_u64().map(|q| PlotId::new(q as u32));
        let choices = economy::borders::candidates(r, w.state(), id);
        assert!(
            preview.map_or(choices.is_empty(), |q| choices.contains(&q)),
            "{center}: {preview:?} vs {choices:?}"
        );
        let stored = num(&meter["ticks"]) * 25;
        w.edit_city(id, |city| {
            city.culture_stored = (stored / 64) as i32;
            city.culture_fraction = (stored % 64) as u8;
            city.culture_border_count = num(&meter["levels"]) as u16;
            city.next_culture_plot = preview;
            city.queue.clear();
        });
    }
    // Hypothetical next activation. Two cities will both fill their
    // meters. The earlier city takes their shared cached volcano.
    let shared = PlotId::new(2407);
    let mut claimed = Vec::new();
    for center in [2741, 2578] {
        let (id, city) = w.state().city_at_plot(PlotId::new(center)).unwrap();
        assert_eq!(city.next_culture_plot, Some(shared));
        assert_eq!(economy::border_turns(r, w.state(), id), Some(1));
        let levels = city.culture_border_count;
        let opening = economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), id);
        let calls = w.state().rng().gameplay.call_count();
        economy::settle_opening(&mut w, id, opening, crate::Activation::Live).unwrap();
        assert_eq!(
            w.state().rng().gameplay.call_count() - calls,
            if center == 2741 { 1 } else { 2 }
        );
        let updated = w.state().cities().get(id).unwrap();
        assert_eq!(updated.culture_border_count, levels + 1);
        claimed.push(*updated.territory.last().unwrap());
    }
    assert_eq!(claimed[0], shared);
    assert_ne!(claimed[1], shared);
}

#[test]
fn training_population_retries_idle_workers_before_food() {
    let r = stock_rules();
    let (mut state, _, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = state.world_mut(&mut context);
    let item = ProductionItem::Unit(UnitKind::Warrior);
    order(&mut w, city, item);
    w.edit_city(city, |c| {
        c.population = 2;
        c.queue[0].progress = c.queue[0].cost - 100;
        c.worked_plots.clear();
    });
    let opening = economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), city);
    assert_eq!(opening.food_q8, 512);
    let step = economy::settle_opening(&mut w, city, opening, crate::Activation::Live).unwrap();
    assert_eq!(step.completed, Some(item));
    // Two new grassland jobs give a surplus of two. The dry capital
    // has one spare Housing, halving positive growth.
    assert_eq!(economy::city_housing(r, w.state(), city), 3);
    assert_eq!(step.food_change_q8, 256);
    assert_eq!(w.state().cities().get(city).unwrap().worked_plots.len(), 2);
    let reports: Vec<_> = context
        .notices()
        .iter()
        .rev()
        .filter_map(|d| match d {
            crate::Notice::CityPlot(row) => Some((row.city, None)),
            crate::Notice::CityPopulation(row) => Some((row.city, Some(row.population))),
            _ => None,
        })
        .take(3)
        .collect();
    assert_eq!(reports, [(city, Some(2)), (city, None), (city, None)]);
}

#[test]
fn training_population_obeys_original_owner_minimum_and_purchase_path() {
    let r = stock_rules();
    let unit = r
        .units
        .iter()
        .find(|u| u.key == "suleiman_janissary")
        .unwrap();
    let item = ProductionItem::Unit(unit.kind);
    for (size, foreign, purchased, expected) in [
        (3, false, false, 2),
        (2, false, false, 2),
        (3, true, false, 3),
        (3, false, true, 2),
        (2, false, true, 2),
        (3, true, true, 3),
    ] {
        let (mut state, actor, city) = grassland_city();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let p = w.player_mut(actor).unwrap();
        p.leader = Some(Leader::Suleiman);
        p.unique_units.insert(unit.kind.index());
        p.techs.insert(unit.prereq_tech.unwrap().index());
        p.strategic_stock[ResourceKind::Niter.index()] = 20;
        w.edit_city(city, |c| {
            c.population = size;
            if foreign {
                c.original_owner = PlayerId::new(1);
            }
        });
        economy::reassign_citizens(&mut w, city);
        if purchased {
            economy::purchase(&mut w, city, item);
        } else {
            order(&mut w, city, item);
            w.edit_city(city, |c| c.queue[0].progress = c.queue[0].cost - 100);
            let opening =
                economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), city);
            assert_eq!(
                economy::settle_opening(&mut w, city, opening, crate::Activation::Live)
                    .unwrap()
                    .completed,
                Some(item)
            );
        }
        assert!(w.state().units().iter().any(|(_, u)| u.kind == unit.kind));
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            (c.population, c.worked_plots.len()),
            (expected, usize::from(expected))
        );
    }
}

pub(super) fn second_city(
    d: &Value,
    w: &mut WorldMut<'_>,
    capital: CityId,
    trade_envoy: impl Fn(&mut WorldMut<'_>) -> PlayerId,
) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let row = &d["cities"][1];
    assert_eq!(row["founded"], w.state().turn());
    let site = PlotId::new(num(&row["plot"]));
    let unit = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == UnitKind::Settler)
        .unwrap()
        .0;
    assert_eq!(
        crate::lifecycle::can_found_city(r, w.state(), actor, unit).unwrap(),
        site
    );
    let second = crate::lifecycle::apply_found_city(w, actor, unit, site, String::new());
    let settler = ProductionItem::Unit(UnitKind::Settler);
    order(w, capital, settler);
    let find = |s: &GameState, k| {
        s.units()
            .iter()
            .find(|(_, u)| u.owner == actor && u.kind == k)
            .unwrap()
            .0
    };
    let builder = find(w.state(), UnitKind::Builder);
    let trader = find(w.state(), UnitKind::Trader);
    w.move_unit(builder, PlotId::new(2828));
    let p = w.player_mut(actor).unwrap();
    p.techs.insert(TechKind::Pottery.index());
    p.techs.insert(TechKind::Irrigation.index());
    let granary = ProductionItem::Building(BuildingKind::Granary);
    order(w, second, granary);

    crate::visibility::refresh_all(w);

    let mut target = None;
    for turn in 28..=50 {
        w.set_turn(turn);
        let t = turn.to_string();
        let n = if turn <= 41 { 2 } else { 3 };
        let cities = &w.state().players().get(actor).unwrap().cities;
        assert_eq!(cities.len(), n);
        let b = economy::treasury::budget(r, w.state(), actor, |id, y| {
            let c = w.state().cities().get(id).unwrap();
            let row = d["cities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["plot"] == c.plot.index())
                .unwrap();
            let e = report(d, row);
            assert_eq!(c.population, e["Population"][&t], "T{turn} {:?}", c.plot);
            // After the second Settler the order is unknown. Quote the
            // militaristic envoy rate without committing further production.
            let production = if id == capital && turn > 36 {
                i64::from(economy::production_yield(r, w.state(), capital, settler)) / 100
            } else {
                y.production_q8 / 256
            };
            for (k, amount) in [
                ("Food", y.food_q8 / 256),
                ("Production", production),
                ("Gold", y.income.gold / 256),
                ("Science", y.income.science / 256),
                ("Culture", y.income.culture / 256),
                ("Faith", y.income.faith / 256),
            ] {
                assert_eq!(amount, e[k][&t], "T{turn} {:?} {k}", c.plot);
            }
            if id == second {
                assert_eq!(c.has_building(BuildingKind::Granary), turn >= 45);
                assert_eq!(
                    u8::from(c.has_building(BuildingKind::Granary)),
                    e["BuildingsConstructed"][&t]
                );
                assert_eq!(
                    c.luxury_amenities,
                    if (29..=34).contains(&turn) { 1 } else { 0 }
                );
            }
        });
        for (k, amount) in [
            ("SCIENCEPERTURN", b.total.science),
            ("CULTURE", b.total.culture),
        ] {
            assert_eq!(
                amount,
                (d["graphs"][k][turn as usize - 1][1].as_f64().unwrap() * 256.) as i64,
                "{k} T{turn}"
            );
        }
        if turn == 48 {
            let third = w.state().city_at_plot(PlotId::new(2905)).unwrap().1;
            for plot in [2989, 2821] {
                assert!(third.worked_plots.contains(&PlotId::new(plot)));
            }
        }
        if turn == 50 {
            plaza(d, w, capital, target.unwrap());
            hubs::advance(d, w.state(), capital, second, trader);
            break;
        }
        if turn <= 29 {
            economy::treasury::settle_precise(w, actor, b.net_precise(), b.unit_disc);
            assert_eq!(
                w.state().players().get(actor).unwrap().gold_precise(),
                (d["graphs"]["TOTALGOLD"][turn as usize][1].as_f64().unwrap() * 256.) as i64
                    * crate::state::income::TICK
            );
        }
        for id in w.state().players().get(actor).unwrap().cities.clone() {
            let opening =
                economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), id);
            let step = economy::settle_opening(w, id, opening, crate::Activation::Live).unwrap();
            let expected = if turn == 36 && id == capital {
                Some(settler)
            } else if turn == 44 && id == second {
                Some(granary)
            } else {
                None
            };
            assert_eq!(step.completed, expected, "T{turn} {id:?}");
        }
        let c = w.state().cities().get(capital).unwrap();
        if turn == 31 {
            assert_eq!((c.food_stored, c.food_fraction), (300, 0));
            assert!(c.worked_plots.contains(&PlotId::new(2996)));
        }
        if turn == 36 {
            assert_eq!(c.culture_border_count, 5);
            assert_eq!((c.food_stored, c.food_fraction), (2300, 0));
        }
        economy::trade::settle_routes(w, actor);
        if turn == 49 {
            let minor = trade_envoy(w);
            // The seat 19 ledger has two influence signals on T49.
            assert_eq!(w.state().effective_envoys(actor, minor), 2);
            target = Some(minor);
            iron::mine(d, w, second);
        }
        if turn == 28 {
            let route = economy::trade::prepare_route(r, w.state(), actor, trader, second).unwrap();
            economy::trade::apply_establish_route(w, route);
        }
        if let Some(plot) = match turn {
            28 => Some(2828),
            31 => Some(2826),
            34 => Some(2824),
            _ => None,
        } {
            let site = PlotId::new(plot);
            assert_eq!(
                d["end"]["plots"][site.index()]["im"],
                "IMPROVEMENT_PLANTATION"
            );
            // Supply locations and fresh movement. Travel is not logged.
            w.move_unit(builder, site);
            w.edit_unit(builder, |u| {
                u.movement = c6_core::MovementPoints::from_whole(2)
            });
            assert_eq!(
                economy::can_build_improvement(
                    r,
                    w.state(),
                    actor,
                    builder,
                    ImprovementKind::Plantation
                )
                .unwrap(),
                site
            );
            economy::apply_build_improvement(w, builder, site, ImprovementKind::Plantation);
        }
        if turn == 32 {
            let p = w.player_mut(actor).unwrap();
            p.active_policies_mut()
                .retain(|&k| k != PolicyKind::GodKing);
            p.active_policies_mut().push(PolicyKind::UrbanPlanning);
        }
        if turn == 34 {
            assert!(w.state().units().get(builder).is_none());
            // A loss of Cocoa access would explain the second city's
            // fall back to Displeased. The partner and price are unknown.
            let mut terms = crate::state::diplomacy::Terms::default();
            terms
                .give
                .resources
                .push((w.state().board().resource(PlotId::new(2828)).unwrap(), 1));
            w.add_deal(crate::state::diplomacy::Deal {
                from: actor,
                to: PlayerId::new(1),
                active: true,
                expires: 64,
                terms,
            });
            economy::allocate_luxuries(w, actor);
        }
        if turn == 48 {
            classical(d, w);
        }
        if turn == 42 {
            district(d, w, capital, 0, DistrictKind::CommercialHub);
        }
        if turn == 41 {
            assert_eq!(turn, d["cities"][2]["founded"]);
            // Supply Animal Husbandry by the third founding. At size
            // two, Horses plus Honey account for seven Food.
            w.player_mut(actor)
                .unwrap()
                .techs
                .insert(TechKind::AnimalHusbandry.index());
            let site = PlotId::new(num(&d["cities"][2]["plot"]));
            let unit = find(w.state(), UnitKind::Settler);
            w.move_unit(unit, site);
            crate::lifecycle::can_found_city(r, w.state(), actor, unit).unwrap();
            crate::lifecycle::apply_found_city(w, actor, unit, site, String::new());
        }
    }
}

// Summary district counts include placed sites. The separate empire
// completion graph dates the first two finishes. Supply the final sites
// and their ownership without inferring construction orders.
fn district(
    d: &Value,
    w: &mut WorldMut<'_>,
    capital: CityId,
    index: usize,
    kind: c6_core::DistrictKind,
) {
    let row = &d["cities"][0]["districts"][index];
    assert_eq!(
        row["type"],
        if index == 0 {
            "DISTRICT_COMMERCIAL_HUB"
        } else {
            "DISTRICT_GOVERNMENT"
        }
    );
    assert_eq!(
        d["graphs"]["TOTALDISTRICTSBUILT"][index][0],
        w.state().turn()
    );
    let plot = PlotId::new(num(&row["plot"]));
    w.claim_plot_for_city(capital, plot);
    economy::complete_item(w, capital, ProductionItem::District { kind, plot });
}

fn classical(d: &Value, w: &mut WorldMut<'_>) {
    use crate::progression::{ages, grant_civic};
    use c6_rules::Era;
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let rival = PlayerId::new(1);
    let turn = w.state().turn();
    let moments = &d["classical"];
    for n in 0..3 {
        assert_eq!(moments[n][0], turn);
    }
    assert_eq!(
        d["totals"]["GovernmentInUseByType"]["GOVERNMENT_CHIEFDOM"],
        turn
    );
    // Both recorded moments are personal firsts. Supply a prior rival
    // achievement and the cumulative score before the transition.
    let score = num(&d["turns"][turn as usize - 1]["era"]);
    w.edit_age(actor, |a| a.era_score = score);
    w.remember_moment(rival, crate::state::MomentKey::GovernmentTier(1));
    w.player_mut(rival)
        .unwrap()
        .civics
        .insert(CivicKind::PoliticalPhilosophy.index());
    assert!(ages::advance(w, Era::Classical).contains(&(actor, Age::Golden)));
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(p.ages.era_start_score, score);
    assert_eq!(ages::thresholds(p), (48, 62));
    grant_civic(w, actor, CivicKind::PoliticalPhilosophy);
    assert_eq!(
        w.state().players().get(actor).unwrap().ages.era_score,
        score + num(&moments[1][1])
    );
    government::can_adopt_government(r, w.state(), actor, GovernmentKind::Autocracy).unwrap();
    government::adopt(w, actor, GovernmentKind::Autocracy);
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(government::policy_slots(r, w.state(), p), [1, 1, 0, 2]);
    assert_eq!(p.active_policies, [PolicyKind::UrbanPlanning]);
    assert_eq!(
        p.ages.era_score,
        score + num(&moments[1][1]) + num(&moments[2][1])
    );
    assert_eq!(p.ages.era_score, d["turns"][turn as usize]["era"]);
    // Restoration alone leaves the production modifier detached. Supply
    // a move to a wildcard as a possible enactment for the T49 comparison.
    assert!(!p.has_policy_effects(PolicyKind::UrbanPlanning));
    let mut cards = government::placements(r, w.state(), p);
    cards[0].position = crate::state::PolicyPosition {
        slot: PolicySlotKind::Wildcard,
        index: 0,
    };
    let p = w.player_mut(actor).unwrap();
    p.enact_policy(PolicyKind::UrbanPlanning);
    p.set_policy_slots(&cards);
    assert!(p.has_policy_effects(PolicyKind::UrbanPlanning));
    // T48 occurrence 31781967 names the card but not its slot.
    let league = r
        .policies
        .iter()
        .find(|k| k.key == "diplomatic_league")
        .unwrap()
        .kind;
    p.active_policies_mut().push(league);
    let p = w.state().players().get(actor).unwrap();
    let dedication = Dedication::PenBrushAndVoice;
    assert!(ages::available(p, Era::Classical).any(|v| v == dedication));
    w.edit_age(actor, |a| {
        a.dedications.insert(dedication as usize);
        a.dedication_choices -= 1;
    });
}

fn plaza(d: &Value, w: &mut WorldMut<'_>, capital: CityId, minor: PlayerId) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let moment = &d["classical"][3];
    w.set_turn(num(&moment[0]));
    // The doubled trade envoy supplies the capital Gold step.
    let before = economy::city_yields(r, w.state(), capital);
    let e = report(d, &d["cities"][0]);
    assert_eq!(before.gold / 100, e["Gold"]["50"]);
    assert_eq!(d["graphs"]["GOVERNORTITLES"][2][0], w.state().turn());
    let titles = w.state().players().get(actor).unwrap().governor_titles;
    district(d, w, capital, 1, DistrictKind::Government);
    assert_eq!(
        w.state().players().get(actor).unwrap().governor_titles,
        titles + 1
    );
    assert_eq!(
        economy::city_yields(r, w.state(), capital).culture - before.culture,
        100
    );
    let score = w.state().players().get(actor).unwrap().ages.era_score;
    diplomacy::give_free_envoy(w, actor, minor);
    assert_eq!(w.state().suzerain(minor), Some(actor));
    let total = w.state().players().get(actor).unwrap().ages.era_score;
    assert_eq!(total, score + num(&moment[1]));
    assert_eq!(total, d["turns"][50]["era"]);
    let mut trial = w.state().clone();
    iron::educator(
        d,
        &mut trial.world_mut(&mut crate::SimRuntime::setup()),
        capital,
    );
    // Isolate the next building increments. The dates and Governor
    // Title constrain their identities without identifying the queues.
    let mut control = w.state().clone();
    let mut context = crate::SimRuntime::setup();
    let mut w = control.world_mut(&mut context);
    let hall = r
        .buildings
        .iter()
        .find(|b| b.key == "gov_wide")
        .unwrap()
        .kind;
    let counts = &e["BuildingsConstructed"];
    for (index, (turn, building)) in [
        (54u32, BuildingKind::Monument),
        (59, BuildingKind::Market),
        (62, hall),
    ]
    .into_iter()
    .enumerate()
    {
        w.set_turn(turn);
        assert_eq!(counts[turn.to_string()], index + 1);
        assert_eq!(counts[(turn + 1).to_string()], index + 2);
        let before = economy::city_yields(r, w.state(), capital);
        economy::complete_item(&mut w, capital, ProductionItem::Building(building));
        let after = economy::city_yields(r, w.state(), capital);
        if building == hall {
            let p = w.state().players().get(actor).unwrap();
            assert_eq!(d["graphs"]["GOVERNORTITLES"][3][0], turn);
            assert_eq!(p.governor_titles, titles + 2);
            assert!(
                p.government_legacies
                    .contains(GovernmentKind::Autocracy.index())
            );
            assert_eq!(after, before + c6_core::Yields::whole(1, 1, 1, 1, 1, 1));
        } else {
            let (k, gain) = if building == BuildingKind::Market {
                ("Gold", after.gold - before.gold)
            } else {
                ("Culture", after.culture - before.culture)
            };
            assert_eq!(
                gain / 100,
                (num(&e[k][(turn + 1).to_string()]) - num(&e[k][turn.to_string()])) as i32
            );
        }
    }
}

#[test]
fn pasture_reports_annexation_before_spending_the_builders_last_charge() {
    use crate::state::reports::{BuilderChange, CityPlotChange};
    let r = stock_rules();
    let (mut state, actor, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = state.world_mut(&mut context);
    let p = w.player_mut(actor).unwrap();
    p.leader = Some(Leader::JohnCurtin);
    p.techs.insert(TechKind::AnimalHusbandry.index());
    let site = PlotId::new(41);
    let claim = PlotId::new(42);
    w.set_resource(site, ResourceKind::Cattle);
    let unit = crate::world::spawn_unit(&mut w, actor, UnitKind::Builder, site, None);
    w.edit_unit(unit, |u| u.charges = 1);
    assert_eq!(
        economy::can_build_improvement(r, w.state(), actor, unit, ImprovementKind::Pasture),
        Ok(site)
    );
    assert_eq!(w.state().board().city_owner(claim), None);
    economy::apply_build_improvement(&mut w, unit, site, ImprovementKind::Pasture);
    assert_eq!(w.state().board().city_owner(claim), Some(city));
    assert!(w.state().units().get(unit).is_none());
    let entries = &context.notices();
    let acquired=entries.iter().position(|d|matches!(d,crate::Notice::CityPlot(row) if row.plot==claim && row.change==CityPlotChange::Acquired)).unwrap();
    let reported = |change| {
        entries
            .iter()
            .position(
                |d| matches!(d,crate::Notice::Builder(row) if row.unit==unit && row.change==change),
            )
            .unwrap()
    };
    let built = reported(BuilderChange::Improved {
        plot: site,
        improvement: ImprovementKind::Pasture,
    });
    let spent = reported(BuilderChange::Charges {
        previous: 1,
        remaining: 0,
    });
    assert!(acquired < built && built < spent);
}

#[test]
fn policy_expiry_reports_each_condition_in_physical_order() {
    use crate::state::reports::GovernmentEvent::PolicyObsoleted;
    let r = stock_rules();
    let (mut s, actor, _) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = s.world_mut(&mut context);
    w.runtime_mut()
        .collect_notices_for(c6_core::PlayerId::new(0));
    let dark = r
        .policies
        .iter()
        .find(|d| d.key == "monasticism")
        .unwrap()
        .kind;
    w.set_world_era(c6_rules::Era::Information);
    let p = w.player_mut(actor).unwrap();
    p.set_government(GovernmentKind::Autocracy);
    p.civics.insert(
        r.policy(PolicyKind::GodKing)
            .obsolete_civic
            .unwrap()
            .index(),
    );
    *p.active_policies_mut() = vec![PolicyKind::GodKing, dark];
    assert!(government::expire_policies(&mut w, actor));
    assert!(!government::expire_policies(&mut w, actor));
    let reports: Vec<_> = w
        .runtime_mut()
        .take_notices()
        .into_iter()
        .filter_map(|v| match v {
            crate::Notice::Government { event, .. } => Some(event),
            _ => None,
        })
        .collect();
    assert_eq!(
        reports,
        [
            PolicyObsoleted(PolicyKind::GodKing),
            PolicyObsoleted(dark),
            PolicyObsoleted(dark)
        ]
    );
}

#[test]
fn potala_loss_retracts_retained_builder_policy_once() {
    use crate::state::reports::GovernmentEvent::*;
    let r = stock_rules();
    let (mut s, actor, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    context.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = s.world_mut(&mut context);
    w.runtime_mut()
        .collect_notices_for(c6_core::PlayerId::new(0));
    let site = PlotId::new(41);
    let wonder = r
        .wonders
        .iter()
        .find(|d| d.key == "potala_palace")
        .unwrap()
        .kind;
    w.complete_wonder(wonder, city, site);
    let card = r.policies.iter().find(|d| d.key == "ilkum").unwrap();
    let p = w.player_mut(actor).unwrap();
    p.set_government(GovernmentKind::Autocracy);
    p.civics.insert(card.prereq_civic.unwrap().index());
    p.active_policies_mut().push(card.kind);
    let layout = government::Layout::before(r, w.state(), actor);
    w.set_wonder_pillaged(site, true);
    layout.rebuild(&mut w);
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(p.active_policies, [card.kind]);
    assert_eq!(p.unit_production_rounding_q8(UnitKind::Builder), -1);
    let reports: Vec<_> = w
        .runtime_mut()
        .take_notices()
        .into_iter()
        .filter_map(|v| match v {
            crate::Notice::Government { event, .. } => Some(event),
            _ => None,
        })
        .collect();
    assert_eq!(
        reports,
        [
            PolicyCleared(card.kind),
            GovernmentChanged(GovernmentKind::Autocracy)
        ]
    );
}
