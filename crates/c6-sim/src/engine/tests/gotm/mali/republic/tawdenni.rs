//! The last recorded launch from Tawdenni to Vatican City is also the first.
use super::*;
use crate::economy::trade;
use crate::world::spawn_unit;
use c6_core::Yields;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_tawdenni() {
    let (pair, mut state, cities) = controlled_growth(69);
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let origin = cities[1];
    let entry = &pair["cities"][1];
    let history = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["uid"] == entry["uid"])
        .unwrap();

    // The city name, district type and itinerary are checked separately by
    // observations_226.py. Only one seat-eight district completion is recorded.
    let completions = pair["ownership"]["TOTALDISTRICTSBUILT"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["seat"] == 8)
        .collect::<Vec<_>>();
    assert_eq!(
        completions,
        [&serde_json::json!({"seat":8,"turn":35,"count":1})]
    );
    for plot in [2212, 2296] {
        assert_eq!(pair["end"]["plots"][plot]["saved_owner"], 8);
        assert_eq!(pair["end"]["plots"][plot]["placed"], true);
    }
    let minor = envoy(&mut w, CityState::VaticanCity);
    let center = PlotId::new(2212);
    let settler = spawn_unit(r, &mut w, minor, i.settler, center, None);
    let destination =
        crate::lifecycle::apply_found_city(r, i, &mut w, minor, settler, center, String::new());
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        destination,
        ProductionItem::District {
            kind: i.holy_site,
            plot: PlotId::new(2296),
        },
    );
    // Supply final Desert assignments. The save does not date transfers.
    for (n, p) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        if p["t"] == "TERRAIN_DESERT"
            && let Some(index) = pair["cities"]
                .as_array()
                .unwrap()
                .iter()
                .take(3)
                .position(|c| c["id"] == p["oc"])
        {
            let plot = PlotId::new(n as u32);
            if w.state()
                .board()
                .geometry()
                .distance(PlotId::new(2888), plot)
                <= 3
                && w.state().board().city_owner(plot) != Some(cities[index])
            {
                crate::climate::coast::claim(r, &mut w, cities[index], plot);
            }
        }
    }
    let campus = ProductionItem::District {
        kind: i.campus,
        plot: PlotId::new(2804),
    };
    order(&mut w, origin, campus);
    economy::queue::retain_orders(&mut w, origin, |_| false);
    let path = [
        2888, 2887, 2886, 2885, 2884, 2799, 2716, 2632, 2549, 2465, 2381, 2296, 2212,
    ]
    .map(PlotId::new);
    w.update_player_sight(ACTOR, |s, _, _| {
        for p in path {
            s.discovered.insert(p.index());
        }
    });
    // Use the archived edge. Other explored plots and prior roads are unknown.
    w.remember_itinerary(origin, destination, path.to_vec());
    for turn in 69..=85 {
        w.set_turn(turn);
        let key = turn.to_string();
        let c = w.state().cities().get(origin).unwrap();
        assert_eq!(history["Population"][&key], c.population);
        assert_eq!(history["DistrictsConstructed"][&key], c.districts.len());
        assert_eq!(
            history["BuildingsConstructed"][&key],
            c.buildings.iter_ones().count()
        );
        let values = economy::city_output_whole(r, w.state(), origin);
        for (k, v) in ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
            .into_iter()
            .zip(values)
        {
            assert_eq!(history[k][&key], v, "T{turn} {k} {values:?}");
        }
        if turn == 85 {
            break;
        }
        if turn == 84 {
            assert_eq!(
                pair["graphs"]["TOTALDISTRICTSBUILT"][8],
                serde_json::json!([84, 1.0])
            );
            order(&mut w, origin, campus);
            w.edit_city(origin, |c| c.queue[0].progress = c.queue[0].cost - 500);
        }
        let rt = SimRuntime::rebuild(w.state());
        let completed = economy::settle_city_activation(r, &mut w, &rt, origin);
        assert_eq!(completed, (turn == 84).then_some(campus), "T{turn}");
        if turn > 80 {
            trade::settle_routes(r, &mut w, ACTOR);
        }
        match turn {
            80 => {
                let c = w.state().cities().get(origin).unwrap();
                let flats = c
                    .territory
                    .iter()
                    .filter(|&&p| {
                        w.state().board().terrain(p) == Terrain::Desert
                            && !w.state().board().is_hills(p)
                            && w.state().board().geometry().distance(c.plot, p) <= 3
                    })
                    .collect::<Vec<_>>();
                assert_eq!(flats.len(), 8, "{flats:?}");
                let trader = spawn_unit(r, &mut w, ACTOR, i.trader, path[0], None);
                let route = trade::prepare_route(r, w.state(), ACTOR, trader, destination).unwrap();
                assert_eq!(route.path, path);
                trade::apply_establish_route(r, i, &mut w, route);
                assert_eq!(
                    trade::city_trade_route_yields(r, w.state(), origin),
                    Yields::whole(0, 0, 11, 0, 0, 1)
                );
            }
            81 => {
                assert_eq!(
                    pair["graphs"]["GOVERNORTITLES"][4],
                    serde_json::json!([81, 1.0])
                );
                w.promote_governor(ACTOR, c6_rules::GovernorPromotion::Researcher);
            }
            82 => {
                assert_eq!(pair["start"]["plots"][3945]["r"], "RESOURCE_WINE");
                import(&mut w, PlotId::new(3945));
            }
            _ => {}
        }
    }
}

#[test]
fn gotm_226_trader_checks_endpoint_revelation_before_cached_itinerary() {
    let (r, i) = stock_rules();
    let (mut state, origin) = synthetic_capital();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let path = [55, 54, 53, 52, 51].map(PlotId::new);
    let settler = spawn_unit(r, &mut w, ACTOR, i.settler, path[4], None);
    let destination =
        crate::lifecycle::apply_found_city(r, i, &mut w, ACTOR, settler, path[4], String::new());
    w.remember_itinerary(origin, destination, path.to_vec());
    w.player_mut(ACTOR).unwrap().set_trade_capacity(1);
    let trader = spawn_unit(r, &mut w, ACTOR, i.trader, path[0], None);
    w.update_player_sight(ACTOR, |s, _, _| {
        s.discovered.insert(path[0].index());
        s.discovered.remove(path[4].index());
    });
    assert_eq!(
        trade::prepare_route(r, w.state(), ACTOR, trader, destination).unwrap_err(),
        "city is undiscovered"
    );
    assert!(trade::legal_destinations(r, w.state(), ACTOR, trader).is_empty());
    w.update_player_sight(ACTOR, |s, _, _| {
        s.discovered.insert(path[4].index());
    });
    assert_eq!(
        trade::legal_destinations(r, w.state(), ACTOR, trader),
        [destination]
    );
    assert_eq!(
        trade::prepare_route(r, w.state(), ACTOR, trader, destination)
            .unwrap()
            .path,
        path
    );
}
