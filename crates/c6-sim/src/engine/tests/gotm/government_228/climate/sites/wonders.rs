//! Separate city construction counts and the two original-building graphs.
use super::*;
use crate::{SimRuntime, progression::culture};
use c6_rules::Era;
use c6_state::ProductionOrder;

#[test]
#[ignore = "requires GOTM 228 wonder moments and city reports"]
fn gotm_228_philadelphia_wonders() {
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let history = d["wonder_history"].as_array().unwrap();
    let (r, i) = stock_rules();
    let mut s = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let cities = d["cities"].as_array().unwrap();
    let found = |w: &mut WorldMut<'_>, row: &Value| {
        w.set_turn(num(&row["founded"]));
        crate::lifecycle::apply_found_city(
            r,
            i,
            w,
            A,
            UnitId::NONE,
            PlotId::new(num(&row["plot"])),
            String::new(),
        )
    };
    let mut hosts: Vec<_> = cities[..8].iter().map(|row| found(&mut w, row)).collect();
    let city = hosts[4];
    let item = |row: &Value| {
        let def = r
            .wonders
            .iter()
            .find(|v| v.collection_index as u32 == num(&row["kind"]))
            .unwrap();
        assert_eq!(
            format!("BUILDING_{}", def.key.to_uppercase()),
            row["building"]
        );
        ProductionItem::Wonder {
            kind: def.kind,
            plot: PlotId::new(num(&row["plot"])),
        }
    };
    let colosseum = item(&history[0]);
    let kilwa = item(&history[2]);
    let arena = r.buildings.iter().find(|b| b.key == "arena").unwrap().kind;
    let amphitheater = r
        .buildings
        .iter()
        .find(|b| b.key == "amphitheater")
        .unwrap();
    let theater = PlotId::new(2577);
    for q in [2493, 2661, 2577, 2660, 2580] {
        w.transfer_territory(city, PlotId::new(q));
    }
    let mut p = w.player_mut(A).unwrap();
    p.insert_tech(i.irrigation);
    p.insert_tech(i.bronze_working);
    p.insert_tech(i.machinery);
    p.insert_civic(r.building(arena).prereq_civic.unwrap());
    p.insert_civic(amphitheater.prereq_civic.unwrap());
    p.set_era(Era::Renaissance);
    w.set_world_era(Era::Medieval);
    let district = |w: &mut WorldMut<'_>, kind, q| {
        let plot = PlotId::new(q);
        w.set_feature(plot, Feature::None);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, ProductionItem::District { kind, plot });
    };
    district(&mut w, i.commercial_hub, 2493);
    district(&mut w, i.entertainment_complex, 2661);
    assert!(economy::can_produce(r, w.state(), city, colosseum).is_err());
    w.add_city_building(city, arena);
    // Zero investment isolates the two distinct reservations and active-site gate.
    let select = |w: &mut WorldMut<'_>, item, cost| {
        economy::can_produce(r, w.state(), city, item).unwrap();
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            economy::city_production_cost_hundredths(r, w.state(), c, item),
            cost
        );
        economy::queue::place_order(
            r,
            w,
            city,
            ProductionOrder {
                item,
                cost,
                progress: 0,
                fraction: 0,
            },
            false,
        );
    };
    w.set_turn(num(&history[0]["start"]));
    select(&mut w, colosseum, 40000);
    w.set_turn(109);
    district(&mut w, i.theater_square, 2577);
    hosts.push(found(&mut w, &cities[8]));
    w.set_turn(num(&history[2]["start"]));
    select(&mut w, kilwa, 71000);
    let active = |s: &GameState, q| {
        economy::wonder_construction::contributor_site(s, A, PlotId::new(q)).is_some()
    };
    assert!(!active(w.state(), 2660) && active(w.state(), 2580));
    assert_eq!(w.state().players().get(A).unwrap().wonders_constructed, 0);
    let adjacency =
        |s: &GameState| economy::district_adjacency_yields(r, s, i.theater_square, theater).culture;
    let earlier = adjacency(w.state());
    assert_eq!(earlier, 300);
    let effects = |s: &GameState, id| {
        let ctx = EvalContext::for_city(A, id);
        (
            economy::city_amenities(r, s, id).wonders,
            modifiers::sum_i32(r, s, TargetKind::City, Channel::LoyaltyPerTurn, &ctx),
            modifiers::sum_yields(r, s, TargetKind::City, Channel::YieldFlat, &ctx).culture,
        )
    };
    let baseline: Vec<_> = hosts.iter().map(|&id| effects(w.state(), id)).collect();
    let counts = |s: &GameState| {
        let p = s.players().get(A).unwrap();
        (
            p.buildings_constructed,
            p.wonders_constructed,
            p.ages.era_score,
        )
    };
    w.set_turn(num(&history[0]["turn"]));
    select(&mut w, colosseum, 40000);
    assert!(active(w.state(), 2660) && !active(w.state(), 2580));
    let before = counts(w.state());
    let rt = SimRuntime::rebuild(w.state());
    // Supply the full price. Funding and order of the two completions are unknown.
    assert_eq!(
        economy::credit_production(r, &mut w, &rt, city, 40000),
        Some(colosseum)
    );
    assert_eq!(
        counts(w.state()),
        (before.0 + 1, 1, before.2 + num(&history[0]["score"]))
    );
    assert_eq!(adjacency(w.state()), 500);
    for (n, &host) in hosts.iter().enumerate() {
        let (a, l, c) = baseline[n];
        let bonus = if matches!(n, 0 | 1 | 3 | 4) { 2 } else { 0 };
        assert_eq!(
            effects(w.state(), host),
            (a + bonus, l + bonus, c + 100 * bonus)
        );
        if bonus > 0 {
            let report = report(&d, &cities[n]);
            let extra = if host == city {
                (adjacency(w.state()) - earlier + amphitheater.yields.culture) / 100
            } else {
                0
            };
            assert_eq!(
                num(&report["Culture"]["119"]) - num(&report["Culture"]["118"]),
                (bonus + extra) as u32
            );
        }
    }
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::Building(amphitheater.kind),
    );
    assert_eq!(counts(w.state()).0, before.0 + 2);
    assert_eq!(amphitheater.yields.culture, 200);
    let tourism = |s: &GameState| culture::city_tourism_per_turn(r, s, city).unwrap();
    let row = report(&d, &cities[4]);
    assert_eq!(tourism(w.state()), row["Tourism"]["119"]);
    hosts.push(found(&mut w, &cities[9]));
    w.player_mut(A).unwrap().set_era(Era::Industrial);
    assert_eq!(tourism(w.state()), row["Tourism"]["122"]);
    hosts.push(found(&mut w, &cities[10]));
    // Exercise completion signals alone for the later wonders. The saved
    // moments name their hosts but do not identify the production sources.
    for (n, event) in history.iter().enumerate().skip(1) {
        let t = num(&event["turn"]);
        w.set_turn(t);
        let index = cities
            .iter()
            .position(|c| c["plot"] == event["host"])
            .unwrap();
        let host = hosts[index];
        let plot = PlotId::new(num(&event["plot"]));
        if w.state().board().city_owner(plot) != Some(host) {
            w.transfer_territory(host, plot);
        }
        let before = counts(w.state());
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, &mut w, &rt, host, item(event));
        let after = counts(w.state());
        assert_eq!((after.0 - before.0, after.1), (1, n as u32 + 1));
        if t == 138 {
            assert_eq!(tourism(w.state()), row["Tourism"]["139"]);
        }
    }
    assert_eq!(counts(w.state()).1, d["turns"][202]["wonders"]);
}
