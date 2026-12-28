//! GOTM 222. Controlled inputs between observed city and empire samples.
use super::*;
use crate::{SimRuntime, economy};
use c6_rules::Difficulty;

#[test]
#[ignore = "requires C6_GOTM_222 from scripts/gotm/extract.py with city yields"]
fn gotm_222_opening() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_222").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["seat"]["leader"], "LEADER_SHAKA");
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Deity));
    for (n, p) in pair["start"]["plots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        if let Some(key) = p["r"].as_str() {
            let key = key.strip_prefix("RESOURCE_").unwrap();
            let k = r
                .resources
                .iter()
                .find(|k| k.key.eq_ignore_ascii_case(key))
                .unwrap_or_else(|| panic!("{key}"));
            w.set_resource(PlotId::new(n as u32), k.kind);
        }
    }
    let records = [0, 1].map(|n| report(&pair, &pair["cities"][n]));
    let mut cities = Vec::new();
    let mut gold = pair["graphs"]["TOTALGOLD"][0][1].as_f64().unwrap();
    let monument = ProductionItem::Building(i.monument);
    let scout = ProductionItem::Unit(i.scout);
    let settler = ProductionItem::Unit(i.settler);
    for turn in 1..=40 {
        w.set_turn(turn);
        let index = (turn - 1) as usize;
        let row = &pair["turns"][index];
        assert_eq!(row["turn"], turn);
        for (&id, record) in cities.iter().zip(&records) {
            let c = w.state().cities().get(id).unwrap();
            let t = turn.to_string();
            assert_eq!(record["Population"][&t], c.population, "T{turn}");
            let output = economy::city_output_whole(r, w.state(), id);
            for (key, n) in ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
                .into_iter()
                .zip(output)
            {
                assert_eq!(
                    record[key][&t], n,
                    "T{turn} {} {key} {:?} {output:?}",
                    record["plot"], c.worked_plots
                );
            }
        }
        let income =
            economy::treasury::income_with_production(r, i, w.state(), actor, |_, _, _, _| {});
        for (key, rate) in [
            ("CULTURE", income.culture),
            ("SCIENCEPERTURN", income.science),
            ("FAITHPERTURN", income.faith),
        ] {
            let sample = &pair["graphs"][key][index];
            assert_eq!(sample[0], turn);
            assert_eq!(
                sample[1].as_f64().unwrap() * 256.,
                rate as f64,
                "T{turn} {key}"
            );
        }
        if turn <= 31 {
            assert_eq!(
                pair["graphs"]["TOTALGOLD"][index][1].as_f64().unwrap(),
                gold,
                "T{turn}"
            );
            gold += income.gold as f64 / 256.;
        }
        if turn == 40 {
            break;
        }
        for &id in &cities {
            let rt = SimRuntime::rebuild(w.state());
            let completed = economy::settle_city_activation(r, &mut w, &rt, id);
            if id == cities[0] {
                if let Some(item) = completed {
                    let c = w.state().cities().get(id).unwrap();
                    eprintln!("T{turn} {item:?} overflow {}", c.production_overflow);
                    if item == monument {
                        assert_eq!(row["stats"]["BuildingsConstructed"], 1);
                        assert_eq!(records[0]["BuildingsBuiltByType"]["BUILDING_MONUMENT"], 1);
                        order(&mut w, id, scout);
                    } else if item == scout {
                        let reports = &w.state().players().get(actor).unwrap().training_reports;
                        let unit = reports.last().unwrap().2;
                        let first = reports.len() == 1;
                        w.move_unit(unit, PlotId::new(if first { 1577 } else { 1579 }));
                        order(&mut w, id, if first { scout } else { settler });
                    } else {
                        assert_eq!((turn, item), (25, settler));
                    }
                }
            }
        }
        match turn {
            1 | 29 => {
                let entry = &pair["cities"][cities.len()];
                assert_eq!(entry["founded"], turn);
                let site = PlotId::new(num(&entry["plot"]));
                let unit = if turn == 1 {
                    crate::world::spawn_unit(r, &mut w, actor, i.settler, site, None)
                } else {
                    let &(_, kind, unit) = w
                        .state()
                        .players()
                        .get(actor)
                        .unwrap()
                        .training_reports
                        .last()
                        .unwrap();
                    assert_eq!(kind, i.settler);
                    w.move_unit(unit, site);
                    unit
                };
                let id = crate::lifecycle::apply_found_city(
                    r,
                    i,
                    &mut w,
                    actor,
                    unit,
                    site,
                    String::new(),
                );
                cities.push(id);
                if turn == 1 {
                    // Supply one citizen lock to distinguish tied opening plots.
                    assert_eq!(pair["start"]["plots"][1652]["r"], "RESOURCE_BANANAS");
                    economy::citizens::lock(r, &mut w, id, PlotId::new(1652), 1);
                    order(&mut w, id, monument);
                }
            }
            8 => {
                // The village is recorded. Test the population reward independently
                // of the unobserved unit, site and random stream.
                assert_eq!(row["stats"]["GoodyHutsPopped"], 1);
                let c = w.state().cities().get(cities[0]).unwrap();
                assert_eq!((c.population, c.food_stored), (2, 600));
                assert!(c.food_stored < economy::food_threshold_hundredths(c.population));
                crate::progression::religion::benefits::change(r, &mut w, cities[0], |c| {
                    c.population += 1
                });
            }
            13 => w
                .player_mut(actor)
                .unwrap()
                .active_policies_mut()
                .push(i.god_king),
            30 => {
                // T30 has two advances in each tree. Only the counts matter
                // for pricing. The balance change identifies a 55 gold debit.
                assert_eq!(row["stats"]["TechsAcquired"], 2);
                assert_eq!(row["stats"]["CivicsAcquired"], 2);
                let mut p = w.player_mut(actor).unwrap();
                p.insert_tech(i.pottery);
                p.insert_tech(i.animal_husbandry);
                p.insert_civic(i.c_code_of_laws);
                p.insert_civic(i.c_foreign_trade);
                let site = PlotId::new(1508);
                let price =
                    economy::plot_purchase_cost(r, w.state(), actor, cities[1], site).unwrap();
                assert_eq!(price, 5500);
                gold -= price as f64 / 100.;
                crate::climate::coast::claim(r, &mut w, cities[1], site);
                economy::reassign_citizens(r, &mut w, cities[1]);
            }
            32 => {
                // Final ownership and improvements are known, dates are supplied.
                let site = PlotId::new(1508);
                assert_eq!(pair["end"]["plots"][1508]["oc"], records[1]["id"]);
                assert_eq!(pair["end"]["plots"][1508]["im"], "IMPROVEMENT_FARM");
                let builder = crate::world::spawn_unit(r, &mut w, actor, i.builder, site, None);
                economy::apply_build_improvement(r, i, &mut w, builder, site, i.farm);
                economy::citizens::lock(r, &mut w, cities[1], site, 1);
            }
            35 => {
                let site = PlotId::new(1435);
                assert_eq!(pair["end"]["plots"][1435]["im"], "IMPROVEMENT_CAMP");

                let builder = crate::world::spawn_unit(r, &mut w, actor, i.builder, site, None);
                economy::apply_build_improvement(r, i, &mut w, builder, site, i.camp);
            }
            37 => {
                // Isolate one new luxury and removal of God King. Neither
                // the source of amenities nor the policy choices are saved.
                let mut p = w.player_mut(actor).unwrap();
                p.active_policies_mut().clear();
                p.free_luxuries_mut().push((i.silk, 1));
                economy::reconcile_luxury_amenities(r, &mut w);
            }
            38 => w
                .player_mut(actor)
                .unwrap()
                .active_policies_mut()
                .push(i.urban_planning),
            _ => {}
        }
    }
}

// The two Maize deposits in the opening are occupied by the Holy Site
// and Colosseum in the final map. Supply controlled improvements and
// demand to isolate the removal events inside PreCreate, before cleanup.
#[test]
fn gotm_222_maize_placement_redistributes_luxuries() {
    let (r, i) = stock_rules();
    let maize = r.resources.iter().find(|d| d.key == "maize").unwrap().kind;
    let colosseum = r
        .wonders
        .iter()
        .find(|d| d.key == "colosseum")
        .unwrap()
        .kind;
    let arena = r.buildings.iter().find(|d| d.key == "arena").unwrap().kind;
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(74, 46, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        74 * 46,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let mut p = w.player_mut(actor).unwrap();
    p.set_leader(Some(Leader::Shaka));
    p.insert_tech(i.astrology);
    p.insert_tech(i.pottery);
    p.insert_civic(i.c_games_and_recreation);
    let [capital, _, _, _, host] = [1578, 1510, 1798, 2026, 1084].map(|n| {
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            actor,
            UnitId::NONE,
            PlotId::new(n),
            String::new(),
        );
        w.edit_city(id, |c| c.population = 4);
        id
    });
    w.set_terrain(PlotId::new(1084), Terrain::Grassland, false);
    w.set_feature(PlotId::new(1084), Feature::Floodplains);
    let venue = PlotId::new(937);
    w.claim_plot_for_city(host, venue);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        host,
        ProductionItem::District {
            kind: i.entertainment_complex,
            plot: venue,
        },
    );
    economy::create_building(r, &mut w, host, arena);
    w.player_mut(actor)
        .unwrap()
        .free_luxuries_mut()
        .push((i.silk, 1));
    let grants =
        |s: &GameState| [capital, host].map(|id| s.cities().get(id).unwrap().luxury_amenities);
    for (plot, item) in [
        (
            PlotId::new(936),
            ProductionItem::District {
                kind: i.holy_site,
                plot: PlotId::new(936),
            },
        ),
        (
            PlotId::new(1011),
            ProductionItem::Wonder {
                kind: colosseum,
                plot: PlotId::new(1011),
            },
        ),
    ] {
        for farm in [None, Some(false), Some(true)] {
            let mut trial = s.clone();
            let mut w = trial.world_mut(&mut log);
            w.claim_plot_for_city(host, plot);
            w.set_terrain(plot, Terrain::Plains, false);
            w.set_resource(plot, maize);
            if let Some(pillaged) = farm {
                w.set_improvement(plot, i.farm);
                w.set_improvement_pillaged(plot, pillaged);
            }
            w.edit_city(host, |c| c.population = 1);
            economy::reconcile_luxury_amenities(r, &mut w);
            assert_eq!(grants(w.state()), [1, 0]);
            w.edit_city(host, |c| c.population = 10);
            economy::citizens::lock(r, &mut w, host, plot, 1);
            assert!(
                w.state()
                    .cities()
                    .get(host)
                    .unwrap()
                    .worked_plots
                    .contains(&plot)
            );
            order(&mut w, host, item);
            let b = w.state().board();
            assert_eq!(b.resource(plot), None);
            assert_eq!(b.improvement(plot), None);
            let c = w.state().cities().get(host).unwrap();
            assert!(!c.worked_plots.contains(&plot));
            assert!(!c.locked_plots.contains(&plot));
            assert_eq!(
                grants(w.state()),
                if farm.is_some() { [0, 1] } else { [1, 0] },
                "{item:?} {farm:?}"
            );
            assert!(
                !w.state()
                    .players()
                    .get(actor)
                    .unwrap()
                    .allocation_resources
                    .iter()
                    .any(|entry| entry.kind == maize)
            );
        }
    }
}
