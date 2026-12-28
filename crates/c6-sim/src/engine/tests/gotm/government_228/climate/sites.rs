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
        // The v5 registry order determines the draw within each severity.
        let mut cones = std::mem::take(&mut ds.volcanoes);
        for site in &sites[6..] {
            let p = PlotId::new(num(&site["plot"]));
            let mut v = cones.swap_remove(cones.iter().position(|v| v.plot == p).unwrap());
            v.named = site["named"] == true;
            v.active_since = site["active"].as_u64().map(|turn| turn as u32);
            ds.volcanoes.push(v);
        }
        assert!(cones.is_empty());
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
    w.set_turn(203);
    sample(&d, &mut w);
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
