use super::*;
use c6_core::StockRng;
use c6_rules::disasters::EVENTS;

#[test]
fn fertility_slots_survive_removal_and_regrowth() {
    let (mut state, _, _) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [a, b, c] = [49, 31, 40].map(PlotId::new);
    let food = Yields::whole(1, 0, 0, 0, 0, 0);
    let production = Yields::whole(0, 1, 0, 0, 0, 0);
    w.add_fertility(a, food);
    w.add_fertility(b, Yields::ZERO);
    w.add_fertility(a, Yields::whole(-1, 0, 0, 0, 0, 0));
    w.add_fertility(c, production);
    assert_eq!(
        w.state().climate().disasters.fertility_entry(a),
        Some(Yields::ZERO)
    );
    let encoded = serde_json::to_vec(&w.state().climate().disasters).unwrap();
    let restored: crate::state::disasters::Disasters = serde_json::from_slice(&encoded).unwrap();
    w.edit_climate(|climate| climate.disasters = restored);
    w.add_fertility(b, food);
    w.add_fertility(a, production);
    w.add_fertility(b, production);
    let ds = &w.state().climate().disasters;
    assert_eq!(
        [a, b, c].map(|p| ds.fertility_index(p)),
        [Some(0), Some(1), Some(2)]
    );
    assert_eq!(ds.fertility(a), production);
    assert_eq!(ds.fertility(b), food + production);
    assert_eq!(ds.fertility(c), production);
    assert_eq!(ds.fertility_entry(PlotId::new(30)), None);
}

pub(super) fn check_prefix(d: &Value, w: &WorldMut<'_>, count: usize) {
    let ds = &w.state().climate().disasters;
    for (i, row) in d["climate"]["extra"].as_array().unwrap().iter().enumerate() {
        let p = PlotId::new(num(&row[0]));
        assert_eq!(
            ds.fertility_index(p),
            (i < count).then_some(i),
            "plot {p:?}"
        );
        if i < count {
            let y = ds.fertility(p);
            let food = num(&row[1][0]) as i32 * 100;
            let production = num(&row[1][1]) as i32 * 100;
            // With no losses, later events can only raise these amounts.
            assert!(y.food <= food && y.production <= production);
            if i < 3 {
                assert_eq!(y, Yields::whole(0, 1, 0, 0, 0, 0));
            }
        }
    }
}

pub(super) fn first_events(d: &Value, w: &mut WorldMut<'_>) {
    let (r, _) = stock_rules();
    let climate = &d["climate"];
    let history = climate["events"].as_array().unwrap();
    // Test streams realizing compatible successes on an empty opening
    // neighborhood. No historical RNG or T8 city state is implied.
    for (index, seed, draws, count) in [(1usize, 307, 60, 3), (2, 4445, 90, 9), (5, 329, 24, 13)] {
        let row = &history[index];
        let plot = PlotId::new(num(&row["plot"]));
        let (source, severity) = match row["kind"].as_str().unwrap() {
            "FLOOD_MAJOR" => (Source::River, Severity::Major),
            "FLOOD_1000_YEAR" => (Source::River, Severity::Extreme),
            "VOLCANO_GENTLE" => (Source::Volcano, Severity::Minor),
            _ => unreachable!(),
        };
        let site = if source == Source::River {
            let id = num(&row["plot"]);
            for bank in climate["banks"][id.to_string()].as_array().unwrap() {
                let p = PlotId::new(num(bank));
                w.set_floodplain(p, id, u8::MAX);
            }
            w.state()
                .climate()
                .disasters
                .rivers
                .iter()
                .position(|x| x.id == id)
                .unwrap()
        } else {
            w.state()
                .climate()
                .disasters
                .volcanoes
                .iter()
                .position(|v| v.plot == plot)
                .unwrap()
        };
        w.set_turn(num(&row["turn"]));
        *w.gameplay_rng() = StockRng::from_seed(seed);
        let event = EVENTS
            .into_iter()
            .find(|e| e.source == source && e.severity == severity)
            .unwrap();
        let result = crate::disasters::apply_at(r, w, event, site);
        assert_eq!(result.plot, plot);
        assert_eq!(w.state().rng().gameplay.call_count(), draws);
        assert_eq!(result.fertility_added, row["gains"]);
        check_prefix(d, w, count);
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with climate records"]
fn gotm_228_global_fertility_balance() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let climate = &d["climate"];
    let extra = climate["extra"].as_array().unwrap();
    let events = climate["events"].as_array().unwrap();
    let total: u32 = extra
        .iter()
        .flat_map(|row| row[1].as_array().unwrap())
        .map(num)
        .sum();
    let mut permanent = 0;
    let mut storms = 0;
    for e in events {
        let n = num(&e["gains"]);
        match e["kind"].as_str().unwrap() {
            "METEOR_SHOWER" => assert_eq!(n, 1), // improvement placement
            "JUNGLE_FIRE" | "FOREST_FIRE" => {
                assert_eq!(n, 1); // ignition itself grants zero
                let age = num(&d["end"]["turn"]) - num(&e["turn"]);
                permanent += u32::from(age >= 2) + u32::from(age >= 6);
            }
            k if k.starts_with("FLOOD_") || k.starts_with("VOLCANO_") => permanent += n,
            k if k.starts_with("DROUGHT_") || k.starts_with("TORNADO_") => assert_eq!(n, 0),
            _ => storms += n,
        }
    }
    assert_eq!((extra.len(), total, storms), (177, 370, 67));
    assert_eq!(total - permanent, storms);
    assert_eq!(events.last().unwrap()["kind"], "FLOOD_MAJOR");
    assert_eq!(events.last().unwrap()["turn"], 203);
    assert_eq!(extra[174][0], climate["fires"][4]["plot"]);
    assert_eq!(extra[175][0], climate["fires"][5]["plot"]);
    assert_eq!(extra[176][0], climate["banks"]["1704"][3]);
}
