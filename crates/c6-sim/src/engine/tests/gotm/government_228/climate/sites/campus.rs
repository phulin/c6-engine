//! Boston's second American Campus. Placement and completion have different clocks.
use super::*;
use crate::state::{MomentKey, ProductionOrder};
use crate::{SimRuntime, combat};
use c6_core::DistrictKind;

#[test]
#[ignore = "requires GOTM 228 second Campus serial and moments"]
fn gotm_228_second_campus() {
    let d: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut s = opening(&d, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let cities = d["cities"].as_array().unwrap();
    let hosts: Vec<_> = cities[..7]
        .iter()
        .map(|row| {
            w.set_turn(num(&row["founded"]));
            crate::lifecycle::apply_found_city(
                &mut w,
                A,
                UnitId::NONE,
                PlotId::new(num(&row["plot"])),
                String::new(),
            )
        })
        .collect();
    let boston = hosts[3];
    let campus = &d["boston_campus"];
    let plot = PlotId::new(num(&campus["moment"][1]));
    let row = report(&d, &cities[3]);
    assert_eq!(row["DistrictsConstructed"]["120"], 5);
    assert_eq!(row["DistrictsConstructed"]["121"], 6);
    assert_eq!(campus["moment"], serde_json::json!([124, 3086, 3]));
    assert_eq!(campus["james"], serde_json::json!([124, 2916, 1]));
    let count = |s: &GameState| s.players().get(A).unwrap().specialty_districts_constructed;
    let graph = |turn: u32| {
        d["graphs"]["TOTALDISTRICTSBUILT"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| num(&event[0]) <= turn)
            .map(|event| event[1].as_f64().unwrap() as u32)
            .sum::<u32>()
    };
    // Reconstruct one compatible distribution of the earlier completions.
    // Neither the identity of every Hub nor the Aqueduct dates are known.
    w.set_turn(120);
    for (n, &city) in hosts.iter().enumerate() {
        w.edit_city(city, |c| {
            c.population = num(&d["turns"][119]["population"][n]) as u16
        });
        for site in cities[n]["districts"].as_array().unwrap() {
            let q = PlotId::new(num(&site["plot"]));
            if !d["opening_sites"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e[1] == site["plot"])
            {
                continue;
            }
            let key = site["type"]
                .as_str()
                .unwrap()
                .strip_prefix("DISTRICT_")
                .unwrap();
            let kind = if key == "THEATER" {
                DistrictKind::TheaterSquare
            } else {
                r.districts
                    .iter()
                    .find(|v| v.key.eq_ignore_ascii_case(key))
                    .unwrap()
                    .kind
            };
            w.transfer_territory(city, q);
            w.set_feature(q, Feature::None);
            economy::complete_item(&mut w, city, ProductionItem::District { kind, plot: q });
        }
    }
    assert_eq!(count(w.state()), graph(120));
    assert_eq!(count(w.state()), 18);
    // Supply the counts and early unlocks for pricing. Research order is unknown.
    let p = w.player_mut(A).unwrap();
    for t in r.techs.iter().take(num(&d["turns"][119]["techs"]) as usize) {
        p.techs.insert(t.kind.index());
    }
    for c in r
        .civics
        .iter()
        .take(num(&d["turns"][119]["civics"]) as usize)
    {
        p.civics.insert(c.kind.index());
    }
    economy::district_cost::refresh_all(&mut w, A);
    w.transfer_territory(boston, plot);
    assert_eq!(d["start"]["plots"][plot.index()]["r"], "RESOURCE_STONE");
    // Test automatic clearing. The pair cannot distinguish an earlier harvest.
    w.set_resource(plot, c6_core::ResourceKind::Stone);
    let item = ProductionItem::District {
        kind: DistrictKind::Campus,
        plot,
    };
    economy::can_produce(r, w.state(), boston, item).unwrap();
    let cost = economy::city_production_cost_hundredths(
        r,
        w.state(),
        w.state().cities().get(boston).unwrap(),
        item,
    );
    assert_eq!(cost, 100 * num(&campus["cost"]) as i32);
    economy::queue::place_request(
        &mut w,
        boston,
        ProductionOrder {
            item,
            cost,
            progress: 0,
            fraction: 0,
        },
        false,
        None,
    );
    assert_eq!(w.state().board().resource(plot), None);
    let id = w.state().board().district(plot).unwrap();
    let defense = |s: &GameState| {
        combat::city_defense_profile(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            boston,
        )
        .unwrap()
        .1
    };
    let before = defense(w.state());
    // Supply exactly the saved price. The split tests the last Q8 progress
    // before completion without assigning the city's unrecorded orders.
    w.set_turn(123);
    assert_eq!(economy::credit_production(&mut w, boston, cost - 100), None);
    assert_eq!(
        economy::district_progress_q8(
            r,
            w.state(),
            w.state().cities().get(boston).unwrap(),
            DistrictKind::Campus
        ),
        i64::from(cost / 100 - 1) * 256
    );
    assert_eq!(count(w.state()), graph(123));
    w.set_turn(124);
    w.edit_age(A, |a| a.era_score = num(&d["turns"][123]["era"]));
    assert_eq!(economy::credit_production(&mut w, boston, 100), Some(item));
    assert_eq!(count(w.state()), graph(124));
    assert_eq!(defense(w.state()), before + 2);
    let science =
        economy::district_adjacency_yields(r, w.state(), DistrictKind::Campus, plot).science;
    assert_eq!(science, 500);
    assert_eq!(
        num(&row["Science"]["125"]) - num(&row["Science"]["124"]),
        science as u32 / 100
    );
    assert!(
        w.state()
            .history()
            .contains(&(A, MomentKey::HighAdjacency(DistrictKind::Campus)))
    );
    let score = w.state().players().get(A).unwrap().ages.era_score;
    assert_eq!(
        score,
        num(&d["turns"][123]["era"]) + num(&campus["moment"][2])
    );
    assert_eq!(
        score + num(&d["wonder_history"][1]["score"]) + num(&campus["james"][2]),
        d["turns"][124]["era"]
    );
    // Counterfactual damage and repair change defense but never the lifetime graph.
    w.edit_district(id, |site| site.pillaged = true);
    assert_eq!(defense(w.state()), before);
    economy::complete_item(&mut w, boston, ProductionItem::RepairDistrict(id));
    assert_eq!(defense(w.state()), before + 2);
    assert_eq!(count(w.state()), graph(124));
}
