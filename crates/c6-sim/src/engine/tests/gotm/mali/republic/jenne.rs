//! Local measurements independent of the T66 Scientific envoy hypothesis.
use super::*;
use c6_core::{BuildingKind, DistrictKind, UnitKind};

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_jenne() {
    jenne(false);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_jenne_grants() {
    jenne(true);
}

fn jenne(with_grants: bool) {
    let (pair, mut state, cities) = controlled_growth(66);
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = cities[2];
    let entry = &pair["cities"][2];
    assert_eq!(entry["plot"], 3051);
    assert_eq!(entry["id"], 196610);
    let history = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["uid"] == entry["uid"])
        .unwrap();
    // Keep the fourth founding and its Honey. Supply a Builder directly
    // since this local control does not reconstruct Niani's building orders.
    let site = PlotId::new(num(&pair["cities"][3]["plot"]));
    let settler = crate::world::spawn_unit(&mut w, ACTOR, UnitKind::Settler, site, None);
    crate::lifecycle::apply_found_city(&mut w, ACTOR, settler, site, String::new());
    economy::reconcile_luxury_amenities(&mut w);
    crate::world::spawn_unit(&mut w, ACTOR, UnitKind::Builder, site, None);
    honey(&pair, &mut w, site);
    w.player_mut(ACTOR)
        .unwrap()
        .unique_districts
        .insert(hub().index());
    let grants = ProductionItem::Project(
        r.projects
            .iter()
            .find(|p| p.key == "campus_research_grants")
            .unwrap()
            .kind,
    );
    for turn in 66..=77 {
        w.set_turn(turn);
        let sample = turn.to_string();
        let current = w.state().cities().get(city).unwrap();
        assert_eq!(history["Population"][&sample], current.population);
        let values = economy::city_output_whole(r, w.state(), city);
        for (k, v) in ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
            .into_iter()
            .zip(values)
        {
            if turn == 70 && k == "Science" && !with_grants {
                assert_eq!((v, num(&history[k][&sample])), (4, 5));
                continue;
            }
            if turn == 70 && k == "Science" {
                // The prior no-project control gave four. A single project
                // credit contributes 285 ticks before Happy, 313 after it.
                assert_eq!(
                    current.project_yields_q8[c6_rules::ProjectYield::Science as usize],
                    285
                );
                let output = economy::opening_yields(
                    &mut crate::modifiers::YieldBatch::new(r, w.state()),
                    city,
                );
                let science = |turn: usize| {
                    (pair["graphs"]["SCIENCEPERTURN"][turn - 1][1]
                        .as_f64()
                        .unwrap()
                        * 256.) as i64
                };
                assert_eq!(
                    science(70) - science(69) - 2 * 141,
                    output.income.science - 1126
                );
            }
            assert_eq!(history[k][&sample], v, "T{turn} {k}");
        }
        if turn >= 69 {
            assert_eq!(
                history["DistrictsConstructed"][&sample],
                current.districts.len()
            );
            assert_eq!(
                history["BuildingsConstructed"][&sample],
                current.buildings.iter_ones().count()
            );
        }
        if turn == 77 {
            break;
        }
        if turn == 68 && with_grants {
            assert_eq!(entry["districts"][0]["plot"], 3135);
            let campus = ProductionItem::District {
                kind: DistrictKind::Campus,
                plot: PlotId::new(3135),
            };
            order(&mut w, city, campus);
            // Supply three Production remaining. The T68 activation puts
            // the other two into overflow before Campus amenities apply.
            w.edit_city(city, |c| c.queue[0].progress = c.queue[0].cost - 300);
        }
        economy::settle_city_activation(&mut w, city);
        match turn {
            68 if !with_grants => district(
                &pair,
                &mut w,
                city,
                3135,
                DistrictKind::Campus,
                "DISTRICT_CAMPUS",
            ),
            68 => {
                let c = w.state().cities().get(city).unwrap();
                assert_eq!((c.production_overflow, c.overflow_fraction), (200, 0));
                economy::can_produce(r, w.state(), city, grants).unwrap();
                let cost = economy::city_production_cost_hundredths(r, w.state(), c, grants);
                economy::queue::place_request(
                    &mut w,
                    city,
                    crate::state::ProductionOrder {
                        item: grants,
                        cost,
                        progress: 0,
                        fraction: 0,
                    },
                    false,
                    None,
                );
            }
            69 => {
                assert_eq!(entry["districts"][1]["plot"], 2967);
                assert_eq!(
                    pair["graphs"]["TOTALDISTRICTSBUILT"][4],
                    serde_json::json!([71, 1.0])
                );
                order(
                    &mut w,
                    city,
                    ProductionItem::District {
                        kind: hub(),
                        plot: PlotId::new(2967),
                    },
                );
                // Test the placed district independently of investment.
                economy::queue::retain_orders(&mut w, city, |_| false);
                lock(&mut w, city, 3050);
            }
            70 => {
                // A site reserves land but gives no purchase discount.
                for (building, price) in [
                    (BuildingKind::Library, 36000),
                    (BuildingKind::Monument, 24000),
                ] {
                    let item = ProductionItem::Building(building);
                    assert_eq!(
                        economy::gold_purchase_cost_hundredths(r, w.state(), city, item),
                        Some(price)
                    );
                    economy::purchase(&mut w, city, item);
                }
            }
            71 => {
                economy::citizens::lock(&mut w, city, PlotId::new(3050), 0);
                lock(&mut w, city, 3135);
            }
            72 => {
                assert_eq!(pair["end"]["plots"][2882]["oc"], entry["id"]);
                crate::climate::coast::claim(&mut w, city, PlotId::new(2882));
                economy::citizens::lock(&mut w, city, PlotId::new(3049), 0);
                lock(&mut w, city, 2882);
            }
            _ => {}
        }
    }
    assert_eq!(
        entry["built"]["BuildingsBuiltByType"]["BUILDING_WATER_MILL"],
        1
    );
    assert_eq!(
        economy::building_output(r, w.state(), city, BuildingKind::WaterMill)
            .unwrap()
            .production,
        109
    );
}

#[test]
fn gotm_226_building_production() {
    let r = stock_rules();
    let (mut state, city) = synthetic_capital();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.edit_city(city, |c| c.engineers.amenities = 2);
    assert_eq!(economy::city_net_amenities(r, w.state(), city), 3);
    let preview = |s: &GameState, b| economy::building_output(r, s, city, b).unwrap().production;
    // +10% adds 25 ticks to the Mill and 51 to the Palace.
    assert_eq!(preview(w.state(), BuildingKind::WaterMill), 109);
    assert_eq!(preview(w.state(), BuildingKind::Palace), 219);
    // A unit order combines the same bonus with Mali's -30%.
    order(&mut w, city, ProductionItem::Unit(UnitKind::Warrior));
    assert_eq!(preview(w.state(), BuildingKind::WaterMill), 80);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_religious_settlements() {
    let (pair, mut state, cities) = controlled_growth(9);
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = cities[0];
    let graph = &pair["graphs"];
    assert_eq!(
        graph["TOTALPANTHEONSFOUNDED"][0],
        serde_json::json!([9, 1.0])
    );
    let earned = (3..=9)
        .map(|turn| graph["FAITHPERTURN"][turn - 1][1].as_f64().unwrap())
        .sum::<f64>();
    assert_eq!(earned, 28.);
    w.player_mut(ACTOR)
        .unwrap()
        .set_faith((earned * 100.) as i64);
    use crate::progression::religion;
    religion::select_pantheon_founder(&mut w);
    let belief = r.belief_by_collection_index(19).unwrap();
    assert_eq!(belief, c6_core::BeliefId::ReligiousSettlements);
    religion::can_found_pantheon(r, w.state(), ACTOR, belief).unwrap();
    religion::apply_found_pantheon(&mut w, ACTOR, belief);
    let s = w.state();
    assert_eq!(s.players().get(ACTOR).unwrap().faith, 300);
    let city = s.cities().get(home).unwrap();
    assert_eq!(city.population, 2);
    let settlers = s
        .units()
        .iter()
        .filter(|(_, u)| u.owner == ACTOR && u.kind == UnitKind::Settler)
        .map(|(_, u)| u.plot)
        .collect::<Vec<_>>();
    assert_eq!(settlers, [city.plot]);
}
