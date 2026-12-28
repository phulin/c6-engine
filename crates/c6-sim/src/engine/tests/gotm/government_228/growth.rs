//! Growth samples precede the corresponding city activation.
use super::*;
use crate::SimRuntime;
use c6_core::CityId;
use c6_state::WorldMut;

pub(super) fn capital(d: &Value, w: &mut WorldMut<'_>, city: CityId, turn: usize) {
    let (r, ids) = stock_rules();
    w.set_turn(turn as u32);
    let t = turn.to_string();
    let e = report(d, &d["cities"][0]);
    let opening = economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), city);
    assert_eq!(opening.food_q8, 256 * i64::from(num(&e["Food"][&t])));
    let rt = SimRuntime::rebuild(w.state());
    let step = economy::settle_opening(r, w, &rt, city, opening).unwrap();
    assert_eq!(step.food_change_q8, if turn <= 8 { 512 } else { 768 });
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
        let unit = crate::world::spawn_unit(r, w, PlayerId::new(0), ids.warrior, hut, None);
        *w.gameplay_rng() = (0..1000)
            .map(c6_core::StockRng::from_seed)
            .find(|rng| {
                let mut rolls = *rng;
                (3200..4000).contains(&rolls.below(4800)) && rolls.below(75) < 40
            })
            .unwrap();
        assert!(crate::movement::villages::enter(r, w, hut, unit));
        let after = w.state().cities().get(city).unwrap();
        assert_eq!((after.population, after.food_stored), (2, 1200));
        // A single inferred lock keeps the three-Food tile through
        // the next expansion. The remaining jobs stay automatic.
        let bananas = PlotId::new(2826);
        let n =
            economy::citizens::next_lock(r, w.state(), PlayerId::new(0), city, bananas).unwrap();
        assert_eq!(n, 1);
        economy::citizens::lock(r, w, city, bananas, n);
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
    let (r, ids) = stock_rules();
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let mut state = opening(&d, Leader::BullMoose);
    continents_228(&mut state);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let row = &d["cities"][11];
    assert_eq!(row["plot"], 4169);
    let e = report(&d, row);
    w.set_turn(2);
    crate::lifecycle::apply_found_city(
        r,
        ids,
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
        r,
        ids,
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(4169),
        String::new(),
    );
    // One ordinary building from the first sample. Supply a Granary.
    assert_eq!(e["BuildingsConstructed"]["140"], 1);
    economy::create_building(r, &mut w, city, ids.granary);
    assert_eq!(economy::city_housing(r, w.state(), city), 7);
    // DoCityGrowth checks the live amenities again after either population change.
    w.edit_city(city, |c| c.luxury_amenities = 2);
    let rt = SimRuntime::rebuild(w.state());
    for t in 140..=150 {
        w.set_turn(t);
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.population, e["Population"][t.to_string()]);
        let opening = economy::OpeningYields {
            food_q8: i64::from(num(&e["Food"][t.to_string()])) * 256,
            ..Default::default()
        };
        economy::settle_opening(r, &mut w, &rt, city, opening).unwrap();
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
    let r = stock_rules().0;
    let mut trial = s.clone();
    let mut log = DeltaLog::new();
    let mut w = trial.world_mut(&mut log);
    let rt = SimRuntime::rebuild(s);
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
            c.growth_notices = c6_state::entities::GrowthNotices {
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
        let step = economy::settle_opening(r, &mut w, &rt, id, opening).unwrap();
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
    let r = stock_rules().0;
    let mut trial = s.clone();
    let mut log = DeltaLog::new();
    let mut w = trial.world_mut(&mut log);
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
    let rt = SimRuntime::rebuild(w.state());
    let mut claimed = Vec::new();
    for center in [2741, 2578] {
        let (id, city) = w.state().city_at_plot(PlotId::new(center)).unwrap();
        assert_eq!(city.next_culture_plot, Some(shared));
        assert_eq!(economy::border_turns(r, w.state(), id), Some(1));
        let levels = city.culture_border_count;
        let opening = economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), id);
        let calls = w.state().rng().gameplay.call_count();
        economy::settle_opening(r, &mut w, &rt, id, opening).unwrap();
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
