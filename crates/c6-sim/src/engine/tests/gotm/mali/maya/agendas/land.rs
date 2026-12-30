use super::*;
use agendas::environment::{improved_percentage, start};

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_maat_and_environmentalist() {
    let (pair, mut s) = submitted_districts();
    let mut context = crate::SimRuntime::setup();
    let w = &mut s.world_mut(&mut context);
    let r = stock_rules();
    let [m, egypt, six] = [0, 3, 6].map(PlayerId::new);
    let cities = w.state().players().get(m).unwrap().cities.clone();
    for &id in &cities {
        w.edit_city(id, |c| c.territory.clear());
    }
    let mut woods = vec![];
    let mut improved = 0;
    for (i, tile) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        if tile["o"] != 0 {
            continue;
        }
        let q = PlotId::from_index(i);
        let j = pair["cities"]
            .as_array()
            .unwrap()
            .iter()
            .position(|c| c["id"] == tile["oc"])
            .unwrap();
        w.claim_plot_for_city(cities[j], q);
        if let Some(key) = tile["im"].as_str() {
            let key = key.strip_prefix("IMPROVEMENT_").unwrap();
            let def = r
                .improvements
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key))
                .unwrap();
            w.set_improvement(q, def.kind);
            improved += 1;
        }
        if tile["f"] == "FEATURE_FOREST" && pair["start"]["plots"][i]["f"].is_null() {
            woods.push(q);
        }
    }
    assert_eq!((improved, woods.len()), (80, 29));
    assert_eq!(improved_percentage(w.state(), m), 21);
    assert_eq!(pair["totals"]["UnitsTrainedByType"]["UNIT_NATURALIST"], 12);
    // Isolate the bare-to-woods changes under mature contact. No
    // other signals, parks or CO2 supplied. Naturalists trained do
    // not identify park completions or dates.
    for (turn, id) in [(44, egypt), (59, six)] {
        w.set_turn(turn);
        w.set_met(id, m);
    }
    w.set_turn(243);
    w.player_mut(egypt)
        .unwrap()
        .set_leader(Some(Leader::Ramses));
    w.player_mut(egypt)
        .unwrap()
        .set_opening_agenda(Some(StandingArmy));
    w.player_mut(egypt)
        .unwrap()
        .set_civic_agenda(Some(Sycophant));
    w.player_mut(six)
        .unwrap()
        .set_civic_agenda(Some(Environmentalist));

    for q in woods {
        w.plant_forest(q);
    }
    for (id, k, value) in [(egypt, Maat, 10), (six, Environment, -6)] {
        assert_eq!(
            w.state().diplomacy().requirements(id, m).feature_removals,
            29
        );
        start(w, id);
        assert_eq!(w.state().diplomacy().opinion(id, m, k).value, value);
    }
}

#[test]
fn maat_excludes_random_land_agendas_from_both_pools() {
    let h = Leader::Ramses.historical_agenda().unwrap();
    for kind in [Exploitative, Environmentalist] {
        assert!(!kind.allowed(h));
        assert!(!kind.compatible(Some(Leader::Ramses), None));
    }
}

#[test]
fn land_use_counts_after_contact_and_samples_only_on_attachment_and_owner_starts() {
    let mut s = seats();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [m, a, b] = [0, 1, 2].map(PlayerId::new);
    let city = found(&mut w, m, 65);
    found(&mut w, b, 85);
    let q = PlotId::new(66);
    let p = PlotId::new(86);
    w.set_feature(q, Feature::Woods);
    w.set_turn(1);
    w.set_met(a, m);
    w.set_met(a, b);
    w.chop_feature(q);
    w.set_met(b, m);
    w.plant_forest(q);
    w.player_mut(b)
        .unwrap()
        .set_opening_agenda(Some(Exploitative));
    for _ in 0..8 {
        w.chop_feature(q);
        w.plant_forest(q);
    }
    let counts =
        |s: &GameState| [a, b].map(|id| s.diplomacy().requirements(id, m).feature_removals);
    assert_eq!(counts(w.state()), [27, 25]);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    assert_eq!(counts(w.state()), [27, 25]);
    let scores = |s: &GameState| {
        [(a, Environment), (b, Exploitation)].map(|(id, k)| s.diplomacy().opinion(id, m, k).value)
    };
    w.set_turn(30);
    start(&mut w, b);
    assert_eq!(scores(w.state()), [0, 0]);
    w.set_turn(31);
    start(&mut w, b);
    w.player_mut(a)
        .unwrap()
        .set_pending_civic_agenda(Some(Environmentalist));
    crate::progression::grant_civic(&mut w, a, c6_core::CivicKind::Nationalism);
    assert_eq!(scores(w.state()), [-6, 10]);
    for _ in 0..10 {
        w.plant_forest(p);
        w.chop_feature(p);
    }
    let plots = [36, 66, 67, 96].map(PlotId::new);
    for tile in plots {
        w.claim_plot_for_city(city, tile);
    }
    w.create_park(crate::state::works::Park {
        founder: m,
        city,
        plots,
    });
    assert_eq!(scores(w.state()), [-6, 10]);
    w.set_turn(32);
    start(&mut w, a);
    assert_eq!(scores(w.state()), [6, 10]);
    start(&mut w, b);
    assert_eq!(scores(w.state()), [6, 0]);
    crate::climate::consume(
        &mut w,
        m,
        c6_core::ResourceKind::Coal,
        10,
        crate::climate::Usage::Power,
    );
    assert_eq!(scores(w.state()), [6, 0]);
    w.set_turn(33);
    start(&mut w, a);
    assert_eq!(scores(w.state()), [-6, 0]);
}
