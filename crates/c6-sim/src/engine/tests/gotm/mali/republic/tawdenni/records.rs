//! Limits from integer city series and exact empire rates, independent of orders.
use super::*;

fn recorded(pair: &Value, graph: &str, turn: usize) -> i64 {
    let sample = &pair["graphs"][graph][turn - 1];
    assert_eq!(sample[0], turn);
    (sample[1].as_f64().unwrap() * 256.) as i64
}

fn series(pair: &Value, index: usize) -> &Value {
    pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["uid"] == pair["cities"][index]["uid"])
        .unwrap()
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_science_across_all_recorded_cities() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let cities = pair["cities"].as_array().unwrap();
    let histories: Vec<_> = (0..9).map(|j| series(&pair, j)).collect();
    // Empire ticks beyond the sum of whole city rates, including any
    // non-city income. Do not assign the difference to any specific city.
    for (turn, extra) in (86..=104).zip([
        552, 737, 737, 752, 494, 466, 595, 799, 671, 799, 799, 671, 1049, 933, 959, 1174, 1214,
        1355, 1239,
    ]) {
        let key = turn.to_string();
        let count = cities
            .iter()
            .take_while(|c| num(&c["appeared"]) < turn as u32)
            .count();
        let total = histories[..count]
            .iter()
            .map(|c| c["Science"][&key].as_i64().unwrap())
            .sum::<i64>();
        assert_eq!(
            recorded(&pair, "SCIENCEPERTURN", turn) - total * 256,
            extra,
            "T{turn}"
        );
        if (88..=91).contains(&turn) {
            assert_eq!(count, 6);
            let others: Vec<_> = histories[..count]
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != 1)
                .map(|(_, c)| num(&c["Science"][&key]))
                .collect();
            assert_eq!(others, [6, 7, 2, 1, if turn < 90 { 1 } else { 2 }]);
        }
    }
}

// Pricing experiments only. Use the surviving directed paths independently
// of whether they were the paths selected at launch.
fn dispatch(w: &mut WorldMut<'_>, path: &[u32]) -> Yields {
    let (r, i) = stock_rules();
    let path = path.iter().copied().map(PlotId::new).collect::<Vec<_>>();
    let start = path[0];
    let end = *path.last().unwrap();
    let origin = w.state().city_at_plot(start).unwrap().0;
    let destination = w.state().city_at_plot(end).unwrap().0;
    w.update_player_sight(ACTOR, |s, _, _| {
        for p in &path {
            s.discovered.insert(p.index());
        }
    });
    w.remember_itinerary(origin, destination, path.clone());
    let trader = spawn_unit(r, w, ACTOR, i.trader, start, None);
    let route = trade::prepare_route(r, w.state(), ACTOR, trader, destination).unwrap();
    assert_eq!(route.path, path);
    let before = trade::city_trade_route_yields(r, w.state(), origin);
    trade::apply_establish_route(r, i, w, route);
    trade::city_trade_route_yields(r, w.state(), origin) - before
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_niani_and_tadmekka_recorded_launches() {
    let (pair, mut state, _) = through_t90();
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.set_turn(93);
    merchants::activate(&pair, &mut w, "ibn_fadlan", 155);
    w.set_turn(99);
    // Akhetaten is acquired much later. Its owner and Campus date at
    // dispatch are unknown. Compare the two district states explicitly.
    let city = &pair["cities"][10];
    assert_eq!(city["plot"], 3649);
    assert_eq!(city["appeared"], 125);
    assert!(city["founded"].is_null());
    let owner = PlayerId::new(3);
    w.set_met(ACTOR, owner);
    let plot = PlotId::new(3649);
    let settler = spawn_unit(r, &mut w, owner, i.settler, plot, None);
    let akhetaten =
        crate::lifecycle::apply_found_city(r, i, &mut w, owner, settler, plot, String::new());
    let home = w.state().players().get(ACTOR).unwrap().capital;
    assert_eq!(
        trade::route_yields(r, w.state(), home, akhetaten).science,
        0
    );
    district(&pair, &mut w, akhetaten, 3647, i.campus, "DISTRICT_CAMPUS");
    let niani = dispatch(
        &mut w,
        &[3059, 3143, 3144, 3229, 3230, 3314, 3399, 3482, 3566, 3649],
    );
    assert_eq!(niani.science, 100);

    w.set_turn(103);
    let tadmekka = dispatch(
        &mut w,
        &[
            3476, 3477, 3478, 3395, 3396, 3312, 3229, 3230, 3231, 3147, 3064, 2980, 2981, 2982,
            2899, 2900,
        ],
    );
    assert_eq!(tadmekka.faith, 200);
    // A Happy city with the recorded population and integral flat
    // sources has these candidate bases. Test the Q8 deltas separately.
    for (j, turn, field, graph, base, bonus, remainder) in [
        (0, 99, "Science", "SCIENCEPERTURN", 1664, niani.science, 0),
        (3, 103, "Faith", "FAITHPERTURN", 2048, tadmekka.faith, -1),
    ] {
        let rates = &series(&pair, j)[field];
        let rate = |amount| {
            let mut income = economy::IncomeQ8 {
                science: amount,
                faith: amount,
                ..Default::default()
            };
            income.modify(Yields::ZERO, 10);
            if j == 0 { income.science } else { income.faith }
        };
        let before = rate(base);
        let after = rate(base + i64::from(bonus) * 256 / 100);
        assert_eq!(rates[turn.to_string()], before / 256);
        assert_eq!(rates[(turn + 1).to_string()], after / 256);
        assert_eq!(
            recorded(&pair, graph, turn + 1) - recorded(&pair, graph, turn) - (after - before),
            remainder
        );
    }
}
