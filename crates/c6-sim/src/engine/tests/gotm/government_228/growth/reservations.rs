//! The city graph counts a district when its site is placed. Its first
//! activation locks a price even if subsequent production goes elsewhere.
use super::*;
use c6_core::DistrictKind;

pub(super) fn quote(d: &Value, s: &GameState, city: CityId, index: usize) {
    let row = &d["opening_sites"][index];
    assert_eq!(row[0], s.turn() + 1);
    let plot = PlotId::new(num(&row[1]));
    let district = s
        .districts()
        .get(s.board().district(plot).unwrap())
        .unwrap();
    assert_eq!(district.city, city);
    assert!(!district.completed);
    assert_eq!(row[2], district.construction_cost);
    assert_eq!(
        s.cities().get(city).unwrap().queue[0].cost,
        district.construction_cost * 100
    );
}

pub(super) fn reserve(
    d: &Value,
    w: &mut WorldMut<'_>,
    city: CityId,
    index: usize,
    kind: DistrictKind,
) {
    let row = &d["opening_sites"][index];
    let plot = PlotId::new(num(&row[1]));
    let item = ProductionItem::District { kind, plot };
    order(w, city, item);
    quote(d, w.state(), city, index);
    // Only the placement is known. Leave subsequent orders unmodeled.
    assert!(economy::queue::retain_orders(w, city, |o| o.item != item));
}

// The empire completed one district here. Only the Campus would give
// the third distinct specialty. Test that possibility on a branch.
pub(super) fn completion(d: &Value, s: &GameState, cities: &[CityId]) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    assert_eq!(d["graphs"]["TOTALDISTRICTSBUILT"][4][0], s.turn());
    let mut branch = s.clone();
    let mut log = DeltaLog::new();
    let mut w = branch.world_mut(&mut log);
    let capital = cities[0];
    let second = cities[1];
    let campus = PlotId::new(2742);
    let boosted = |s: &GameState| {
        s.players()
            .get(actor)
            .unwrap()
            .tech_boosts
            .contains(i.mathematics.index())
    };
    assert!(!boosted(s));
    let history = r
        .civics
        .iter()
        .find(|d| d.key == "recorded_history")
        .unwrap()
        .kind;
    let inspired = |s: &GameState| {
        s.players()
            .get(actor)
            .unwrap()
            .civic_boosts
            .contains(history.index())
    };
    assert!(!inspired(s));
    // Isolate the T78 population effect of withholding the last Settler
    // credit. The archive gives no replacement order or suspension date.
    let mut pause = s.clone();
    let mut trace = DeltaLog::new();
    let mut paused = pause.world_mut(&mut trace);
    let front = s.cities().get(capital).unwrap().queue[0];
    assert_eq!(front.item, ProductionItem::Unit(i.settler));
    paused.edit_city(capital, |c| {
        c.queue.remove(0);
    });
    economy::queue::suspend(&mut paused, capital, front);
    let opening =
        economy::opening_yields(&mut modifiers::YieldBatch::new(r, paused.state()), capital);
    let rt = SimRuntime::rebuild(paused.state());
    economy::settle_opening(r, &mut paused, &rt, capital, opening).unwrap();
    let city = paused.state().cities().get(capital).unwrap();
    assert!(city.suspended.contains(&front));
    assert_eq!(
        city.population,
        report(d, &d["cities"][0])["Population"]["79"],
        "{} + {}/64",
        city.food_stored,
        city.food_fraction
    );

    paused.set_turn(79);
    assert_eq!(d["graphs"]["GOVERNORTITLES"][5][0], 79);
    let titles = paused.state().players().get(actor).unwrap().governor_titles;
    crate::progression::grant_civic(r, &mut paused, actor, history);
    assert_eq!(
        paused.state().players().get(actor).unwrap().governor_titles,
        titles + 1
    );

    // A separate counterfactual. Neither the research balance nor a
    // Builder order at the future Mine can be read from the save.
    let plot = PlotId::new(2825);
    assert_eq!(d["start"]["plots"][plot.index()]["f"], "FEATURE_JUNGLE");
    assert_eq!(d["end"]["plots"][plot.index()]["im"], "IMPROVEMENT_MINE");
    let mut chop = s.clone();
    let mut events = DeltaLog::new();
    let mut trial = chop.world_mut(&mut events);
    let opening = economy::opening_yields(&mut modifiers::YieldBatch::new(r, s), second);
    let rt = SimRuntime::rebuild(s);
    economy::settle_opening(r, &mut trial, &rt, second, opening).unwrap();
    order(
        &mut trial,
        second,
        ProductionItem::District {
            kind: i.campus,
            plot: campus,
        },
    );
    prime_math(&mut trial, actor);
    let before = trial.state().cities().get(second).unwrap();
    let bar = |c: &c6_state::City| i64::from(c.food_stored) * 64 + i64::from(c.food_fraction);
    let expected = bar(before) + 2800 * 64;
    let cost = i64::from(economy::food_threshold_hundredths(before.population)) * 64;
    finish_by_chop(&mut trial, actor, second, plot, 2700);
    let after = trial.state().cities().get(second).unwrap();
    assert_eq!(bar(after), expected % cost);
    // Still short by 447/256 Food even after the regular T78 growth.
    assert_eq!(cost - bar(after), 447 * 25);
    assert_eq!(
        after.population + 1,
        report(d, &d["cities"][1])["Population"]["79"]
    );
    assert!(!inspired(trial.state()));
    let output =
        |s: &GameState, id| economy::opening_yields(&mut modifiers::YieldBatch::new(r, s), id);
    let rt = SimRuntime::rebuild(s);
    economy::complete_item(
        r,
        &mut w,
        &rt,
        second,
        ProductionItem::District {
            kind: i.campus,
            plot: campus,
        },
    );
    assert!(boosted(w.state()));
    assert!(!inspired(w.state()));
    let district = w
        .state()
        .districts()
        .get(s.board().district(campus).unwrap())
        .unwrap();
    assert!(district.completed);
    assert_eq!(district.construction_cost, 131);
    assert_eq!(
        output(w.state(), second).income.science - output(s, second).income.science,
        2 * 256
    );
    assert_eq!(
        output(w.state(), capital).food_q8 - output(s, capital).food_q8,
        256
    );
    assert_eq!(
        report(d, &d["cities"][1])["Science"]["79"],
        output(w.state(), second).income.science / 256
    );
    later_sites(d, w.state(), cities);
}

#[test]
fn district_mathematics_eureka_and_completion_precede_the_new_road() {
    use c6_state::{Delta, delta::ResearchCompletion};
    let (r, i) = stock_rules();
    let (mut s, actor, city) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let finish = |w: &mut WorldMut<'_>, kind, plot| {
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, ProductionItem::District { kind, plot });
    };
    w.edit_city(city, |c| c.population = 7);
    finish(&mut w, i.commercial_hub, PlotId::new(39));
    finish(&mut w, i.government_plaza, PlotId::new(31));
    let site = PlotId::new(41);
    w.player_mut(actor).unwrap().insert_tech(i.writing);
    prime_math(&mut w, actor);
    order(
        &mut w,
        city,
        ProductionItem::District {
            kind: i.campus,
            plot: site,
        },
    );
    assert_eq!(w.state().board().route_tier(site), c6_core::RouteTier::None);
    assert!(
        !w.state()
            .players()
            .get(actor)
            .unwrap()
            .tech_boosts
            .contains(i.mathematics.index())
    );
    let mut events = DeltaLog::new();
    let rt = SimRuntime::rebuild(&s);
    let order = s.cities().get(city).unwrap().queue[0];
    assert_eq!(
        economy::credit_production(
            r,
            &mut s.world_mut(&mut events),
            &rt,
            city,
            order.cost + 125
        ),
        Some(order.item)
    );
    let done = s.cities().get(city).unwrap();
    assert!(done.queue.is_empty());
    assert_eq!((done.production_overflow, done.overflow_fraction), (125, 0));
    assert_eq!(
        done.previous_production,
        Some(c6_state::PreviousProduction::District(i.campus))
    );
    assert_eq!(s.board().route_tier(site), c6_core::RouteTier::Ancient);
    let events = events.entries();
    let tech = events.iter().position(|e| matches!(e, Delta::ResearchCompleted(ResearchCompletion::Technology {tech,..}) if *tech==i.mathematics)).unwrap();
    let road = events
        .iter()
        .position(|e| matches!(e, Delta::PlotChanged {plot} if *plot==site))
        .unwrap();
    let popped = events
        .iter()
        .rposition(|e| matches!(e, Delta::CityChanged { city: id } if *id == city))
        .unwrap();
    assert!(tech < road && road < popped);
}

fn prime_math(w: &mut WorldMut<'_>, actor: PlayerId) {
    let (r, i) = stock_rules();
    let t = r.tech(i.mathematics);
    let cost = crate::progression::scaled_research_cost(t.cost, t.era, w.state().world_era());
    let mut p = w.player_mut(actor).unwrap();
    p.set_tech_progress_precise(
        i.mathematics.index(),
        i64::from(cost) * c6_state::income::CENT - c6_state::income::TICK,
    );
}

fn finish_by_chop(w: &mut WorldMut<'_>, actor: PlayerId, city: CityId, plot: PlotId, preview: i32) {
    let (r, i) = stock_rules();
    let builder = crate::world::spawn_unit(r, w, actor, i.builder, plot, None);
    let plan = economy::actions::prepare_builder_action(
        r,
        w.state(),
        actor,
        builder,
        BuilderAction::RemoveFeature,
    )
    .unwrap();
    assert_eq!(
        (plan.city, plan.yields.production, plan.yields.food),
        (city, preview, preview)
    );
    let campus = w.state().cities().get(city).unwrap().queue[0].item;
    w.edit_city(city, |c| c.queue[0].progress = c.queue[0].cost - preview);
    let rt = SimRuntime::rebuild(w.state());
    assert_eq!(
        economy::actions::apply_builder_action(r, w, &rt, actor, plan),
        Some(campus)
    );
    assert!(
        w.state()
            .players()
            .get(actor)
            .unwrap()
            .has_tech(i.mathematics)
    );
}

#[test]
fn rainforest_prices_food_after_the_campus_completes_mathematics() {
    let (r, i) = stock_rules();
    let (mut s, actor, city) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.edit_city(city, |c| c.population = 7);
    for (kind, q) in [(i.commercial_hub, 39), (i.government_plaza, 31)] {
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::District {
                kind,
                plot: PlotId::new(q),
            },
        );
    }
    // Two of 77 technologies give 2% progress. Three give 3%.
    let mut player = w.player_mut(actor).unwrap();
    player.insert_tech(i.writing);
    player.insert_tech(i.bronze_working);
    prime_math(&mut w, actor);
    order(
        &mut w,
        city,
        ProductionItem::District {
            kind: i.campus,
            plot: PlotId::new(41),
        },
    );
    let forest = PlotId::new(49);
    w.set_feature(forest, c6_rules::Feature::Rainforest);
    finish_by_chop(&mut w, actor, city, forest, 1100);
    assert_eq!(w.state().cities().get(city).unwrap().food_stored, 1200);
}

pub(super) fn fifth_growth(d: &Value, s: &GameState, city: CityId, builder: UnitId) {
    let r = stock_rules().0;
    let actor = PlayerId::new(0);
    let e = report(d, &d["cities"][4]);
    // Test the only vanished first-ring Rainforest on a separate branch.
    // The district on this plot could equally have cleared it much later.
    let rainforest = PlotId::new(2661);
    assert_eq!(d["start"]["plots"][2661]["f"], "FEATURE_JUNGLE");
    assert!(d["end"]["plots"][2661]["f"].is_null());
    let mut branch = s.clone();
    let mut log = DeltaLog::new();
    let mut trial = branch.world_mut(&mut log);
    trial.move_unit(builder, rainforest);
    trial.edit_unit(builder, |u| u.movement = c6_core::MovementPoints::ONE);
    let plan = economy::actions::prepare_builder_action(
        r,
        trial.state(),
        actor,
        builder,
        BuilderAction::RemoveFeature,
    )
    .unwrap();
    assert_eq!(
        (plan.city, plan.yields.food, plan.yields.production),
        (city, 2800, 2800)
    );
    let rt = SimRuntime::rebuild(trial.state());
    economy::actions::apply_builder_action(r, &mut trial, &rt, actor, plan);
    for turn in 81..=84 {
        trial.set_turn(turn);
        let t = turn.to_string();
        let current = trial.state().cities().get(city).unwrap();
        assert_eq!(current.population, e["Population"][&t], "T{turn}");
        let y = economy::opening_yields(&mut modifiers::YieldBatch::new(r, trial.state()), city);
        let stone = PlotId::new(2410);
        assert_eq!(current.worked_plots.contains(&stone), turn >= 83);
        assert_eq!(
            current.food_stored,
            [1900, 2100, 2300, 100][turn as usize - 81]
        );
        assert_eq!(current.food_fraction, 0);
        assert_eq!(
            y.food_q8 / 256,
            e["Food"][&t],
            "T{turn} {:?}",
            current.worked_plots
        );
        if turn <= 83 {
            for (key, v) in [
                ("Production", y.production_q8),
                ("Faith", y.income.faith),
                ("Science", y.income.science),
                ("Gold", y.income.gold),
                ("Culture", y.income.culture),
            ] {
                assert_eq!(
                    v / 256,
                    e[key][&t],
                    "{key} T{turn} {:?}",
                    current.worked_plots
                );
            }
        }
        if turn == 84 {
            assert_eq!(y.production_q8, 9 * 256);
            assert_eq!(e["Production"][&t], 12);
        }
        if turn < 84 {
            economy::settle_opening(r, &mut trial, &rt, city, y).unwrap();
        }
    }
}

// Isolate the three placements after the Campus branch. Supply reported
// populations, without crediting an unknown source of growth or production.
fn later_sites(d: &Value, s: &GameState, cities: &[CityId]) {
    use c6_state::Delta;
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut state = s.clone();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    crate::progression::grant_technology(r, &mut w, actor, i.mathematics);
    w.set_turn(79);
    for (j, &id) in cities.iter().enumerate() {
        let pop = num(&report(d, &d["cities"][j])["Population"]["79"]) as u16;
        let previous = w.state().cities().get(id).unwrap().population;
        if pop > previous {
            w.edit_city(id, |c| c.population = pop);
            economy::citizens::population_changed(r, &mut w, id, previous);
        }
    }
    let y = economy::treasury::budget(r, i, w.state(), actor, |_, _| {});
    // Supplying the population alone reproduces Culture. It overshoots
    // Science and Faith by one apiece before any new citizen orders.
    for (key, value, excess) in [
        ("SCIENCEPERTURN", y.total.science, 256),
        ("CULTURE", y.total.culture, 0),
        ("FAITHPERTURN", y.total.faith, 256),
    ] {
        let recorded = d["graphs"][key][78][1].as_f64().unwrap();
        assert_eq!(value, (recorded * 256.) as i64 + excess, "{key}");
    }
    apprenticeship::prepare(d, &mut w);
    // Fill in the prerequisites omitted from the yield-only branch.
    // Military Tradition supplies the remaining Ancient slot. Military
    // Training would also require it. No acquisition date is implied.
    for key in [
        "craftsmanship",
        "state_workforce",
        "early_empire",
        "military_tradition",
        "games_and_recreation",
        "defensive_tactics",
        "recorded_history",
        "mysticism",
        "theology",
    ] {
        let civic = r.civics.iter().find(|c| c.key == key).unwrap().kind;
        w.player_mut(actor).unwrap().insert_civic(civic);
    }
    w.set_turn(83);
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(d["turns"][83]["civics"], p.civics.count());
    boston(d, &mut w, cities[3]);
    let preserve = r
        .districts
        .iter()
        .find(|d| d.key == "preserve")
        .unwrap()
        .kind;
    for (a, kind) in [i.aqueduct, i.theater_square, preserve]
        .into_iter()
        .enumerate()
    {
        let city = cities[a + 1];
        let index = 12 + a;
        let plot = PlotId::new(num(&d["opening_sites"][index][1]));
        let mut w = state.world_mut(&mut log);
        if w.state().board().city_owner(plot).is_none() {
            economy::borders::annex(r, &mut w, city, plot);
        }
        assert_eq!(w.state().board().city_owner(plot), Some(city));
        if a < 2 {
            assert_eq!(
                w.state().board().feature(plot),
                c6_rules::Feature::Rainforest
            );
        } else {
            assert!(w.state().board().resource(plot).is_some());
        }
        let mut events = DeltaLog::new();
        let mut trial = state.world_mut(&mut events);
        reserve(d, &mut trial, city, index, kind);
        assert_eq!(trial.state().board().feature(plot), c6_rules::Feature::None);
        assert!(trial.state().board().resource(plot).is_none());
        assert!(
            !trial
                .state()
                .cities()
                .get(city)
                .unwrap()
                .worked_plots
                .contains(&plot)
        );
        let entries = events.entries();
        let placed = entries
            .iter()
            .position(|e| matches!(e, Delta::DistrictChanged { plot: p, .. } if *p == plot))
            .unwrap();
        let cleared = entries
            .iter()
            .position(|e| matches!(e, Delta::PlotChanged { plot: p } if *p == plot))
            .unwrap();
        assert!(placed < cleared);
    }
    apprenticeship::complete(d, &mut state.world_mut(&mut log), cities);
}

#[path = "apprenticeship.rs"]
mod apprenticeship;

// The archive dates this completion and gives a locked price. Supply
// the credit in one lump, without inferring its source or timing.
fn boston(d: &Value, w: &mut WorldMut<'_>, city: CityId) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let moment = &d["boston_hub"];
    let plot = PlotId::new(num(&moment[1]));
    let kind = i.commercial_hub;
    let item = ProductionItem::District { kind, plot };
    assert_eq!(moment[0], w.state().turn());
    assert_eq!(moment[1], d["opening_sites"][9][1]);
    let score = num(&d["turns"][82]["era"]);
    w.edit_age(actor, |a| a.era_score = score);
    let row = report(d, &d["cities"][3]);
    let income =
        |s: &GameState| economy::opening_yields(&mut modifiers::YieldBatch::new(r, s), city).income;
    let before = income(w.state());
    order(w, city, item);
    let cost = w.state().cities().get(city).unwrap().queue[0].cost;
    assert_eq!(cost, 13100);
    let rt = SimRuntime::rebuild(w.state());
    assert_eq!(
        economy::credit_production(r, w, &rt, city, cost),
        Some(item)
    );
    assert_eq!(
        economy::district_adjacency_yields(r, w.state(), kind, plot).gold,
        400
    );
    let after = income(w.state());
    for (key, gain) in [
        ("Gold", after.gold - before.gold),
        ("Culture", after.culture - before.culture),
    ] {
        let change = num(&row[key]["84"]) - num(&row[key]["83"]);
        assert_eq!(gain, i64::from(change) * 256, "{key}");
    }
    assert!(
        w.state()
            .history()
            .contains(&(actor, c6_state::MomentKey::HighAdjacency(kind)))
    );
    let total = w.state().players().get(actor).unwrap().ages.era_score;
    assert_eq!(total, score + num(&moment[2]));
    assert_eq!(total, d["turns"][83]["era"]);
}
