use super::*;
use c6_core::StockRng;

#[test]
fn xp2_resume_counts_protected_and_repeated_events_without_double_counting() {
    let (mut state, _, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let bank = PlotId::new(40);
    let cone = PlotId::new(31);
    w.set_floodplain(bank, 12, 0);
    w.set_feature(cone, Feature::Volcano);
    w.edit_climate(|c| {
        let d = &mut c.disasters;
        d.volcanoes[0].eruptions = [0, 1, 0];
        for turn in [4, 9] {
            let mut e = Occurrence::new(turn, Source::River, Severity::Extreme, bank);
            e.river = Some(12);
            e.mitigated = turn == 4;
            d.history.push(e);
        }
        d.history
            .push(Occurrence::new(6, Source::Volcano, Severity::Major, cone));
    });
    for _ in 0..2 {
        w.resume_xp2_climate();
        let d = &w.state().climate().disasters;
        assert_eq!(d.rivers[0].floods, [0, 0, 2]);
        assert_eq!(d.volcanoes[0].eruptions, [0, 1, 0]);
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with site histories"]
fn gotm_228_senegal_and_volcano_weights() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    // A single test farm exercises the damage count. The final map cannot
    // identify the missing improvement or the earlier population.
    let city = crate::lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(2194),
        String::new(),
    );
    let farm = PlotId::new(1704);
    w.claim_plot_for_city(city, farm);
    w.set_improvement(farm, ids.farm);
    let c = &d["climate"];
    let sites = c["sites"].as_array().unwrap();
    let history = c["events"].as_array().unwrap();
    let (last, prior) = history.split_last().unwrap();
    for site in &sites[..6] {
        let id = num(&site["river"]);
        for p in c["banks"][num(&site["plot"]).to_string()]
            .as_array()
            .unwrap()
        {
            w.set_floodplain(PlotId::new(num(p)), id, u8::MAX);
        }
    }
    w.edit_climate(|c| {
        let ds = &mut c.disasters;
        for river in &mut ds.rivers {
            river.named = true;
        }
        for event in prior.iter().filter(|e| e["protected"].is_boolean()) {
            let site = sites.iter().find(|s| s["plot"] == event["plot"]).unwrap();
            let river = site["river"].as_u64().map(|id| id as u32);
            let source = if river.is_some() {
                Source::River
            } else {
                Source::Volcano
            };
            let severity = [Severity::Minor, Severity::Major, Severity::Extreme]
                [num(&event["severity"]) as usize];
            let mut e = Occurrence::new(
                num(&event["turn"]),
                source,
                severity,
                PlotId::new(num(&event["plot"])),
            );
            e.river = river;
            e.mitigated = event["protected"] == true;
            ds.history.push(e);
        }
        assert_eq!(ds.history.len(), 77);
        assert_eq!(
            ds.history
                .iter()
                .filter(|e| e.mitigated)
                .map(|e| e.turn)
                .collect::<Vec<_>>(),
            [156, 190]
        );
    });
    let registry: Vec<_> = sites[6..]
        .iter()
        .map(|v| {
            (
                PlotId::new(num(&v["plot"])),
                v["named"] == true,
                v["active"].as_i64().unwrap() as i32,
            )
        })
        .collect();
    w.restore_xp2_volcanoes(&registry).unwrap();
    w.set_turn(203);
    sample(&d, &mut w);
    let spread = prior.last().unwrap();
    assert_eq!(spread["kind"], "JUNGLE_FIRE");
    assert_eq!(spread["turn"], 203);
    assert_eq!(spread["spread"], true);
    let fire = PlotId::new(num(&spread["plot"]));
    w.edit_climate(|c| {
        let mut e = Occurrence::new(203, Source::RainforestFire, Severity::Major, fire);
        e.spread = true;
        e.end_turn = num(&spread["end"]);
        e.population_lost = num(&spread["pop"]);
        e.fertility_added = num(&spread["gains"]) as i32;
        c.disasters.history.push(e);
    });
    // Counterfactual draws on the same pre-flood state. Deactivate the
    // first active cone, then ticket 357 selects the new first active cone.
    let mut alternative = w.state().clone();
    let mut changes = DeltaLog::new();
    let mut alt = alternative.world_mut(&mut changes);
    *alt.gameplay_rng() = StockRng::from_seed(479);
    crate::disasters::advance(r, &mut alt, false, &mut vec![]);
    let ds = &alt.state().climate().disasters;
    assert_eq!(ds.volcanoes[0].plot, PlotId::new(4285));
    assert_eq!(ds.volcanoes[0].active_since, None);
    let drawn = ds.history.last().unwrap();
    assert_eq!(
        (drawn.plot, drawn.severity),
        (PlotId::new(2445), Severity::Minor)
    );
    // Synthetic draws after the recorded fire spread. The first leaves
    // activity unchanged, then the shared event pool selects the Senegal.
    *w.gameplay_rng() = StockRng::from_seed(59134);
    crate::disasters::advance(r, &mut w, false, &mut vec![]);
    let climate = w.state().climate();
    let odds = &climate.hazard_chances;
    let values = [
        odds.storm,
        odds.drought,
        odds.flood,
        odds.eruption,
        odds.storm_from_warming,
        odds.drought_from_warming,
        odds.flood_from_warming,
        0,
        odds.fire,
        odds.one_off,
        odds.fire_from_warming,
        0,
    ];
    assert_eq!(
        values.map(|x| u32::from(x) * 256),
        c["odds"]
            .as_array()
            .unwrap()
            .iter()
            .map(num)
            .collect::<Vec<_>>()
            .as_slice()
    );
    let ds = &climate.disasters;
    let e = ds.history.last().unwrap();
    assert_eq!(w.state().current_random_event(), Some(e));
    assert!(w.state().current_random_event_at(fire).unwrap().spread);
    assert_eq!(crate::current_affected_cities(w.state()), [city]);
    assert_eq!(e.source, Source::River);
    assert_eq!(e.plot, farm);
    assert_eq!(e.tiles_damaged, last["tiles"]);
    assert_eq!(e.population_lost, last["pop"]);
    assert_eq!(e.units_lost, last["units"]);
    assert_eq!(e.fertility_added, last["gains"]);
    assert!(w.state().board().improvement(farm).is_none());
    assert_eq!(
        ds.fertility(PlotId::new(1621)),
        Yields::whole(0, 1, 0, 0, 0, 0)
    );
    for (site, counts) in sites.iter().zip(
        ds.rivers
            .iter()
            .map(|r| r.floods)
            .chain(ds.volcanoes.iter().map(|v| v.eruptions)),
    ) {
        assert_eq!(serde_json::json!(counts), site["counts"]);
    }
}

#[test]
fn xp2_cones_reject_incomplete_registry_and_expire_independently_of_activity() {
    let (mut state, _, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let [a, b] = [31, 49].map(PlotId::new);
    for p in [a, b] {
        w.set_feature(p, Feature::Volcano);
    }
    let rows = [(b, true, 0), (a, true, 3)];
    assert!(w.restore_xp2_volcanoes(&rows[..1]).is_err());
    assert!(w.restore_xp2_volcanoes(&[rows[0]; 2]).is_err());
    assert_eq!(w.state().climate().disasters.volcanoes[0].plot, a);
    w.restore_xp2_volcanoes(&rows).unwrap();
    assert_eq!(w.state().volcano_at(b).unwrap().active_since, None);
    w.edit_climate(|c| {
        for (turn, severity) in [(5, Severity::Extreme), (6, Severity::Minor)] {
            c.disasters
                .history
                .push(Occurrence::new(turn, Source::Volcano, severity, b));
        }
    });
    w.set_turn(6);
    assert_eq!(w.state().eruption_at(b), Some((Severity::Minor, 1)));
    w.set_turn(7);
    assert_eq!(w.state().eruption_at(b), None);
}

#[test]
#[ignore = "requires both 228 feature manager vectors"]
fn gotm_228_unzen_eruption_duration_and_soil() {
    use c6_rules::disasters::EVENTS;
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, _) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let c = &d["climate"];
    let rows: Vec<_> = c["opening_cones"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (PlotId::new(num(p)), false, -1))
        .collect();
    assert_eq!(rows.len(), 28);
    w.restore_xp2_volcanoes(&rows).unwrap();
    let sites = &c["sites"].as_array().unwrap()[6..];
    let cone = PlotId::new(1214);
    let index = rows.iter().position(|v| v.0 == cone).unwrap();
    assert_eq!(sites[index]["active"], 21);
    // Isolate each recorded discovery, without assigning turns or unit paths.
    let before = w.state().rng().gameplay.call_count();
    for (row, site) in rows.iter().zip(sites) {
        if num(&site["discoverer"]) != 0 {
            w.discover_hazards(row.0);
            w.discover_hazards(row.0);
        }
        assert_eq!(w.state().volcano_at(row.0).unwrap().named, site["named"]);
    }
    assert_eq!(w.state().rng().gameplay.call_count() - before, 26);
    w.edit_climate(|c| c.disasters.volcanoes[index].active_since = Some(21));
    for (i, key) in [(1215, "wheat"), (1297, "rice"), (1130, "coal")] {
        assert_eq!(
            d["start"]["plots"][i]["r"],
            format!("RESOURCE_{}", key.to_uppercase())
        );
        let k = r.resources.iter().find(|v| v.key == key).unwrap().kind;
        w.set_resource(PlotId::new(i as u32), k);
    }
    let ring = [1298, 1215, 1130, 1129, 1213, 1297];
    let events: Vec<_> = c["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["plot"] == 1214)
        .collect();
    assert_eq!(events.len(), 4);
    // One compatible sequence on empty plots. T61 losses are not modeled.
    for (row, seed) in events.into_iter().zip([62, 4, 33217, 509]) {
        let turn = num(&row["turn"]);
        let event = EVENTS
            .into_iter()
            .find(|e| {
                e.source == Source::Volcano && e.severity.index() as u32 == num(&row["severity"])
            })
            .unwrap();
        w.set_turn(turn);
        *w.gameplay_rng() = StockRng::from_seed(seed);
        let result = crate::disasters::apply_at(r, &mut w, event, index);
        assert_eq!(result.fertility_added, row["gains"]);
        assert_eq!(result.end_turn, row["end"]);
        let duration = num(&row["severity"]) + 1;
        for elapsed in 0..=duration {
            w.set_turn(turn + elapsed);
            for p in ring.map(PlotId::new).into_iter().chain([cone]) {
                assert_eq!(
                    w.state().eruption_at(p),
                    (elapsed < duration).then_some((event.severity, duration - elapsed))
                );
            }
        }
    }
    for (n, i) in ring.into_iter().enumerate() {
        let p = PlotId::new(i);
        let end = &d["end"]["plots"][i as usize];
        let b = w.state().board();
        assert_eq!(end["f"], "FEATURE_VOLCANIC_SOIL");
        assert_eq!(b.feature(p), Feature::VolcanicSoil);
        assert_eq!(b.resource(p).is_some(), end["r"].is_string());
        let ds = &w.state().climate().disasters;
        let extra = c["extra"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x[0] == i)
            .unwrap();
        let y = |j: usize| num(&extra[1][j]) as i32;
        assert_eq!(ds.fertility_index(p), Some(n));
        assert_eq!(
            ds.fertility(p),
            Yields::whole(y(0), y(1), y(2), y(3), y(4), y(5))
        );
    }
}

fn named_eruption(severity: Severity) -> c6_rules::disasters::Event {
    c6_rules::disasters::EVENTS
        .into_iter()
        .find(|e| e.source == Source::Volcano && e.severity == severity)
        .unwrap()
}

#[test]
fn gentle_eruption_pillages_each_farm_before_removing_the_next_deposit() {
    let (r, i) = stock_rules();
    let (mut state, _, city) = grassland_city();
    let mut setup = DeltaLog::new();
    let mut w = state.world_mut(&mut setup);
    w.set_feature(PlotId::new(31), Feature::Volcano);
    let farms = [41, 30].map(PlotId::new);
    for p in farms {
        assert_eq!(w.state().board().city_owner(p), Some(city));
        w.set_resource(p, i.wheat);
        w.set_improvement(p, i.farm);
    }
    let mut log = DeltaLog::new();
    crate::disasters::apply_at(
        r,
        &mut state.world_mut(&mut log),
        named_eruption(Severity::Minor),
        0,
    );
    for p in farms {
        assert!(state.board().resource(p).is_none());
        assert!(state.board().is_improvement_pillaged(p));
    }
    let edits: Vec<_> = log
        .entries()
        .iter()
        .filter_map(|e| match e {
            c6_state::Delta::PlotChanged { plot } if farms.contains(plot) => Some(*plot),
            _ => None,
        })
        .take(4)
        .collect();
    assert_eq!(edits, [farms[0], farms[0], farms[1], farms[1]]);
}

#[test]
fn extended_eruption_rolls_beyond_an_impassable_inner_ring() {
    let (r, i) = stock_rules();
    let (mut state, _, _) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let cone = PlotId::new(20);
    w.set_feature(cone, Feature::Volcano);
    for q in w.state().board().geometry().neighbors_raw(cone) {
        w.set_terrain(q, Terrain::Mountain, false);
    }
    w.edit_climate(|c| c.disasters.intensity = c6_rules::disasters::Intensity::Heavy);
    let outer = PlotId::new(22);
    w.set_resource(outer, i.stone);
    let before = w.state().rng().gameplay.call_count();
    // Even the two zero-chance outer rows of a gentle eruption roll.
    crate::disasters::apply_at(r, &mut w, named_eruption(Severity::Minor), 0);
    assert_eq!(w.state().rng().gameplay.call_count() - before, 24);
    assert_eq!(w.state().board().resource(outer), Some(i.stone));
}

#[test]
#[ignore = "requires the prepared 228 pair with Cincinnati moments"]
fn gotm_228_mauna_loa_and_cincinnati() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let cone = PlotId::new(3498);
    let site = w
        .state()
        .climate()
        .disasters
        .volcanoes
        .iter()
        .position(|v| v.plot == cone)
        .unwrap();
    let events: Vec<_> = d["climate"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["plot"] == cone.index())
        .collect();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["kind"], "VOLCANO_CATASTROPHIC");
    assert_eq!(events[0]["turn"], 66);
    assert_eq!(events[1]["turn"], 193);
    w.set_turn(num(&events[0]["turn"]));
    let stones = [3414, 3497].map(PlotId::new);
    for p in stones {
        assert_eq!(d["start"]["plots"][p.index()]["r"], "RESOURCE_STONE");
        w.set_resource(p, i.stone);
    }
    // Isolate deterministic damage on the opening terrain. The save
    // cannot separate the individual fertility rolls of the two eruptions.
    crate::disasters::apply_at(r, &mut w, named_eruption(Severity::Major), site);
    for p in stones {
        assert!(w.state().board().resource(p).is_none());
        assert!(d["end"]["plots"][p.index()]["r"].is_null());
    }
    let c = &d["cincinnati"];
    let center = PlotId::new(num(&c["volcano"][1]));
    assert_eq!(w.state().board().geometry().distance(center, cone), 2);
    assert_eq!(c["golden"][0], c["volcano"][0]);
    assert_eq!(
        num(&d["turns"][87]["era"]) + num(&c["volcano"][2]),
        d["turns"][88]["era"]
    );
    assert_eq!(c["mine"][1], stones[0].index());
    assert_eq!(c["mine"][2], 1);
    let report = report(&d, &d["cities"][5]);
    assert_eq!(report["Food"]["89"], 5);
    assert_eq!(report["Production"]["89"], 3);
    assert_eq!(
        num(&report["Production"]["92"]) - num(&report["Production"]["91"]),
        2
    );
    assert_eq!(d["opening_sites"][17], serde_json::json!([90, 3330, 170]));
}
