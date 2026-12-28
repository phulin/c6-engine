//! GOTM 222. Controlled inputs between observed city and empire samples.
use super::*;
use crate::{SimRuntime, economy};
use c6_rules::{Difficulty, GovernorKind::Pingala, GovernorPromotion::Connoisseur};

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
    let records = [0, 1, 2].map(|n| report(&pair, &pair["cities"][n]));
    let mut cities = Vec::new();
    let mut gold = pair["graphs"]["TOTALGOLD"][0][1].as_f64().unwrap();
    let monument = ProductionItem::Building(i.monument);
    let scout = ProductionItem::Unit(i.scout);
    let settler = ProductionItem::Unit(i.settler);
    let campus = ProductionItem::District {
        kind: i.campus,
        plot: PlotId::new(1651),
    };
    let etemenanki = r
        .wonders
        .iter()
        .find(|d| d.key == "etemenanki")
        .unwrap()
        .kind;
    let improve = |w: &mut c6_state::WorldMut<'_>, city, n: u32, kind| {
        let site = PlotId::new(n);
        assert_eq!(
            pair["end"]["plots"][n as usize]["im"]
                .as_str()
                .unwrap()
                .strip_prefix("IMPROVEMENT_")
                .unwrap()
                .to_ascii_lowercase(),
            r.improvement(kind).key
        );
        if w.state().board().city_owner(site) != Some(city) {
            crate::climate::coast::claim(r, w, city, site);
        }
        let present = w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.plot == site && u.kind == i.builder)
            .map(|(id, _)| id);
        let builder =
            present.unwrap_or_else(|| crate::world::spawn_unit(r, w, actor, i.builder, site, None));
        assert_eq!(
            economy::can_build_improvement(r, w.state(), actor, builder, kind),
            Ok(site)
        );
        economy::apply_build_improvement(r, i, w, builder, site, kind);
    };
    let mut city_matches = 0;
    let mut rate_matches = 0;
    let mut differences = Vec::new();
    for turn in 1..=70 {
        w.set_turn(turn);
        let index = (turn - 1) as usize;
        let row = &pair["turns"][index];
        assert_eq!(row["turn"], turn);
        for (&id, record) in cities.iter().zip(&records) {
            let c = w.state().cities().get(id).unwrap();
            let t = turn.to_string();
            assert_eq!(
                record["DistrictsConstructed"][&t],
                c.districts.len() + c.wonder_districts.len(),
                "T{turn} {id:?}"
            );
            let output = economy::city_output_whole(r, w.state(), id);
            // Carry the simulated food bar across both settlers. Check
            // whole yields independently even at a population mismatch.
            let early = id == cities[0] && matches!(turn, 55 | 56 | 67);
            if record["Population"][&t] != c.population {
                assert!(early, "T{turn} {id:?}");
                differences.push((turn, "Population"));
            } else {
                city_matches += 1;
            }
            if id == cities[0] && turn == 53 {
                let step = economy::growth_forecast(r, w.state(), id)
                    .unwrap()
                    .change_q8;
                let cost = i64::from(economy::food_threshold_hundredths(c.population)) * 256 / 100;
                let stored = (i64::from(c.food_stored) * 64 + i64::from(c.food_fraction)) / 25;
                let first = (turn + 1..=65)
                    .find(|t| record["Population"][t.to_string()] != c.population)
                    .unwrap();
                let activations = i64::from(first - turn);
                let lower = cost - activations * step;
                eprintln!(
                    "T53 food ticks {stored}, T{first} growth requires [{lower}, {})",
                    lower + step
                );
            }
            for (key, n) in ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
                .into_iter()
                .zip(output)
            {
                if record[key][&t] != n {
                    assert!(
                        early
                            && record["Population"][&t] != c.population
                            && if turn == 67 {
                                key != "Faith" && key != "Gold"
                            } else {
                                matches!(key, "Food" | "Production" | "Gold")
                            },
                        "T{turn} {id:?} {key} {output:?}"
                    );
                    differences.push((turn, key));
                }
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
            if sample[1].as_f64().unwrap() * 256. != rate as f64 {
                assert!(
                    matches!(turn, 55 | 56 | 67) && key != "FAITHPERTURN",
                    "T{turn} {key}"
                );
                differences.push((turn, key));
            } else {
                rate_matches += 1;
            }
        }
        if turn <= 31 {
            assert_eq!(
                pair["graphs"]["TOTALGOLD"][index][1].as_f64().unwrap(),
                gold,
                "T{turn}"
            );
            gold += income.gold as f64 / 256.;
        }
        if turn == 70 {
            break;
        }
        economy::collect_strategic_resources(r, &mut w, actor);
        if turn == 56 {
            let id = cities[2];
            assert_eq!(economy::city_output_whole(r, w.state(), id)[1], 4);
            assert_eq!(
                economy::growth_forecast(r, w.state(), id)
                    .unwrap()
                    .change_q8,
                843
            );
        }
        if turn > 37 {
            w.advance_governors(actor);
        }
        for &id in &cities {
            let rt = SimRuntime::rebuild(w.state());
            let completed = economy::settle_city_activation(r, &mut w, &rt, id);
            // Test a possible expenditure of 140 of 145 production.
            // Three more Scouts fit the recorded total, but neither
            // their dates nor the order of purchases is observed.
            if (26..=38).contains(&turn) && id == cities[0] {
                if let Some(item) = completed {
                    let p = w.state().players().get(actor).unwrap();
                    let unit = p.training_reports.last().unwrap().2;
                    if item == ProductionItem::Unit(i.builder) {
                        w.move_unit(unit, PlotId::new(1508));
                    } else {
                        assert_eq!(item, scout);
                        let trained = p
                            .training_reports
                            .iter()
                            .filter(|(_, k, _)| *k == i.scout)
                            .count();
                        assert!(
                            trained
                                <= num(&pair["totals"]["UnitsTrainedByType"]["UNIT_SCOUT"])
                                    as usize
                        );
                        w.move_unit(unit, PlotId::new([1504, 1505, 1580][trained - 3]));
                    }
                    if turn < 38 {
                        order(&mut w, id, scout);
                    }
                }
                continue;
            }
            if turn > 25 {
                let expected = if id == cities[0] {
                    match turn {
                        45 => Some(campus),
                        52 => Some(settler),
                        _ => None,
                    }
                } else if id == cities[1] {
                    match turn {
                        46 => Some(monument),
                        58 => Some(ProductionItem::Building(i.granary)),
                        _ => None,
                    }
                } else {
                    (turn == 67).then_some(monument)
                };
                assert_eq!(completed, expected, "T{turn} {id:?}");
                continue;
            }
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
                        order(&mut w, id, ProductionItem::Unit(i.builder));
                    }
                }
            }
        }
        match turn {
            1 | 29 | 55 => {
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
                }
                order(&mut w, id, monument);
                if turn == 55 {
                    assert_eq!(pair["start"]["plots"][1649]["r"], "RESOURCE_FURS");
                    assert_eq!(w.state().board().city_owner(PlotId::new(1724)), Some(id));
                    let furs = PlotId::new(1649);
                    crate::climate::coast::claim(r, &mut w, id, furs);
                    economy::citizens::lock(r, &mut w, id, furs, 1);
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
            26 => {
                assert_eq!(pair["graphs"]["TOTALPANTHEONSFOUNDED"][0][0], turn);
                let belief = r
                    .beliefs
                    .iter()
                    .find(|d| d.key == "goddess_of_festivals")
                    .unwrap();
                w.claim_pantheon(actor, belief.id);
            }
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
                assert_eq!(pair["end"]["plots"][1508]["oc"], records[1]["id"]);
                improve(&mut w, cities[1], 1508, i.farm);
                economy::citizens::lock(r, &mut w, cities[1], PlotId::new(1508), 1);
            }
            35 => improve(&mut w, cities[1], 1435, i.camp),
            37 => {
                assert_eq!(pair["graphs"]["GOVERNORS"][0][0], turn);
                let mut p = w.player_mut(actor).unwrap();
                p.active_policies_mut().clear();
                p.free_luxuries_mut().push((i.silk, 1));
                p.set_governor_titles(1);
                w.appoint_governor(actor, Pingala);
                w.assign_governor(actor, Pingala, cities[0]);
                economy::reconcile_luxury_amenities(r, &mut w);
            }
            38 => {
                let mut p = w.player_mut(actor).unwrap();
                p.active_policies_mut().push(i.urban_planning);
                p.insert_tech(i.irrigation);
                p.insert_tech(i.mining);
                p.insert_tech(i.writing);
                p.insert_civic(i.c_craftsmanship);
                p.insert_civic(i.c_early_empire);
                assert_eq!(
                    w.state()
                        .cities()
                        .get(cities[0])
                        .unwrap()
                        .production_overflow,
                    500
                );
                assert_eq!(records[0]["DistrictsConstructed"]["39"], 2);
                assert_eq!(pair["cities"][0]["districts"][0]["plot"], 1651);
                crate::climate::coast::claim(r, &mut w, cities[0], PlotId::new(1651));
                order(&mut w, cities[0], campus);
            }
            40 => {
                w.player_mut(actor)
                    .unwrap()
                    .free_luxuries_mut()
                    .push((i.wine, 1));
                improve(&mut w, cities[0], 1724, i.quarry);
            }
            41 => improve(&mut w, cities[0], 1652, i.plantation),
            43 => {
                improve(&mut w, cities[0], 1506, i.plantation);
                economy::citizens::lock(r, &mut w, cities[0], PlotId::new(1724), 1);
            }
            45 => {
                order(&mut w, cities[0], settler);
                assert_eq!(row["stats"]["DistrictsConstructed"], 1);
                w.player_mut(actor).unwrap().free_luxuries_mut().pop();
                improve(&mut w, cities[0], 1502, i.pasture);
                economy::reconcile_luxury_amenities(r, &mut w);
                for n in [1431, 1358, 1650] {
                    crate::climate::coast::claim(r, &mut w, cities[0], PlotId::new(n));
                }
                economy::citizens::lock(r, &mut w, cities[0], PlotId::new(1652), 0);
                for n in [1502, 1358, 1577, 1506] {
                    economy::citizens::lock(r, &mut w, cities[0], PlotId::new(n), 1);
                }
            }
            46 => {
                order(&mut w, cities[1], ProductionItem::Building(i.granary));
                assert_eq!(row["stats"]["BuildingsConstructed"], 1);
                assert_eq!(pair["graphs"]["GOVERNORTITLES"][1][0], turn);
                w.player_mut(actor).unwrap().set_governor_titles(1);
                w.promote_governor(actor, Connoisseur);
                economy::citizens::lock(r, &mut w, cities[0], PlotId::new(1577), 0);
                economy::citizens::lock(r, &mut w, cities[0], PlotId::new(1650), 1);
                crate::climate::coast::claim(r, &mut w, cities[1], PlotId::new(1437));
                economy::citizens::lock(r, &mut w, cities[1], PlotId::new(1437), 1);
            }
            47 => {
                for n in [1502, 1358, 1724, 1506] {
                    economy::citizens::lock(r, &mut w, cities[0], PlotId::new(n), 0);
                }
                for n in [1504, 1505, 1577, 1652] {
                    let site = PlotId::new(n);
                    if w.state().board().city_owner(site).is_none() {
                        crate::climate::coast::claim(r, &mut w, cities[0], site);
                    }
                    economy::citizens::lock(r, &mut w, cities[0], site, 1);
                }
            }
            49 => {
                w.player_mut(actor)
                    .unwrap()
                    .free_luxuries_mut()
                    .push((i.wine, 1));
                economy::reconcile_luxury_amenities(r, &mut w);
            }
            50 => {
                assert_eq!(
                    pair["totals"]["GovernmentInUseByType"]["GOVERNMENT_CHIEFDOM"],
                    turn
                );
                let mut p = w.player_mut(actor).unwrap();
                p.insert_civic(i.c_state_workforce);
                p.insert_civic(i.c_political_philosophy);
                p.change_government(i.classical_republic, turn, None);
                p.active_policies_mut()
                    .extend([i.urban_planning, i.colonization]);
                improve(&mut w, cities[1], 1437, i.pasture);
                for n in [1504, 1650] {
                    economy::citizens::lock(r, &mut w, cities[0], PlotId::new(n), 0);
                }
                for n in [1502, 1506] {
                    economy::citizens::lock(r, &mut w, cities[0], PlotId::new(n), 1);
                }
            }
            51 => {
                // Supply the first cultural envoy category only.
                let minor = w.add_player(Player::new(
                    PlayerId::NONE,
                    String::new(),
                    PlayerKind::CityState,
                    w.state().board().plot_count(),
                    r.techs.len(),
                    r.civics.len(),
                    r.units.len(),
                    r.resources.len(),
                    i.chiefdom,
                ));
                w.player_mut(minor)
                    .unwrap()
                    .set_city_state(Some(c6_rules::CityState::Vilnius));
                w.set_met(actor, minor);
                w.add_envoys(actor, minor, 1);
            }
            52 => {
                let plot = PlotId::new(1653);
                let kind = etemenanki;
                order(&mut w, cities[0], ProductionItem::Wonder { kind, plot });
                economy::citizens::lock(r, &mut w, cities[0], PlotId::new(1577), 0);
                economy::citizens::lock(r, &mut w, cities[0], PlotId::new(1505), 1);
            }
            56 => {
                improve(&mut w, cities[1], 1438, i.plantation);
                economy::citizens::lock(r, &mut w, cities[1], PlotId::new(1508), 0);
                economy::citizens::lock(r, &mut w, cities[1], PlotId::new(1438), 1);
                economy::citizens::lock(r, &mut w, cities[0], PlotId::new(1577), 1);
            }
            63 => {
                let plot = PlotId::new(1360);
                crate::climate::coast::claim(r, &mut w, cities[1], plot);
                economy::citizens::lock(r, &mut w, cities[1], PlotId::new(1438), 0);
                for site in [plot, PlotId::new(1511), PlotId::new(1435)] {
                    economy::citizens::lock(r, &mut w, cities[1], site, 1);
                }
            }
            64 => {
                // Supply only the rival's completion between samples.
                let winner = pair["city_entities"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|c| c["plot"] == 2532 && c["owner"] == 4)
                    .unwrap();
                assert_eq!(winner["WondersConstructed"]["64"], 0);
                assert_eq!(winner["WondersConstructed"]["65"], 1);
                assert_eq!(
                    pair["end"]["plots"][2606]["wonder_type"],
                    "BUILDING_ETEMENANKI"
                );
                let rival = PlayerId::new(4);
                w.set_active_player(rival);
                w.player_mut(rival).unwrap().insert_tech(i.writing);
                let id = crate::lifecycle::apply_found_city(
                    r,
                    i,
                    &mut w,
                    rival,
                    UnitId::NONE,
                    PlotId::new(2532),
                    String::new(),
                );
                let kind = etemenanki;
                let site = ProductionItem::Wonder {
                    kind,
                    plot: PlotId::new(2606),
                };
                order(&mut w, id, site);
                let rt = SimRuntime::rebuild(w.state());
                economy::credit_production(r, &mut w, &rt, id, r.wonder(kind).cost * 100);
                w.set_active_player(actor);
                let c = w.state().cities().get(cities[0]).unwrap();
                assert!(c.queue.is_empty());
                assert_eq!(c.production_salvage, 8250);
            }
            65 => {
                let mut p = w.player_mut(actor).unwrap();
                p.set_governor_titles(1);
                w.promote_governor(actor, c6_rules::GovernorPromotion::Researcher);
                let kind = r
                    .wonders
                    .iter()
                    .find(|d| d.key == "hanging_gardens")
                    .unwrap()
                    .kind;
                order(
                    &mut w,
                    cities[0],
                    ProductionItem::Wonder {
                        kind,
                        plot: PlotId::new(1653),
                    },
                );
                for n in [1435, 1511] {
                    economy::citizens::lock(r, &mut w, cities[1], PlotId::new(n), 0);
                }
                for n in [1438, 1436] {
                    economy::citizens::lock(r, &mut w, cities[1], PlotId::new(n), 1);
                }
            }
            68 => {
                let rival = PlayerId::new(2);
                w.set_active_player(rival);
                let mut p = w.player_mut(rival).unwrap();
                p.insert_tech(i.irrigation);
                p.insert_tech(i.mining);
                let site = PlotId::new(902);
                let id = crate::lifecycle::apply_found_city(
                    r,
                    i,
                    &mut w,
                    rival,
                    UnitId::NONE,
                    PlotId::new(1051),
                    String::new(),
                );
                crate::climate::coast::claim(r, &mut w, id, site);
                let kind = r
                    .wonders
                    .iter()
                    .find(|d| d.key == "hanging_gardens")
                    .unwrap()
                    .kind;
                order(&mut w, id, ProductionItem::Wonder { kind, plot: site });
                let rt = SimRuntime::rebuild(w.state());
                economy::credit_production(r, &mut w, &rt, id, r.wonder(kind).cost * 100);
                w.set_active_player(actor);
                let c = w.state().cities().get(cities[0]).unwrap();
                assert_eq!(c.production_salvage, 7200);
                assert!(c.queue.is_empty());
                assert_eq!(
                    w.state().players().get(actor).unwrap().wonders_lost_plots,
                    [PlotId::new(1653); 2]
                );
            }
            69 => {
                w.player_mut(actor).unwrap().insert_tech(i.currency);
                let plot = PlotId::new(1653);
                assert_eq!(pair["cities"][0]["districts"][1]["plot"], 1653);
                order(
                    &mut w,
                    cities[0],
                    ProductionItem::District {
                        kind: i.commercial_hub,
                        plot,
                    },
                );
            }
            _ => {}
        }
    }
    eprintln!(
        "{city_matches} whole city samples and {rate_matches} rates matched, differences {differences:?}"
    );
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

// T109–110 records a two-person decline. Compare a single change
// with two losses without attributing either sequence to the player.
#[test]
fn gotm_222_capital_worker_locks_after_population_loss() {
    let (r, i) = stock_rules();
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
    w.player_mut(actor).unwrap().set_leader(Some(Leader::Shaka));
    let center = PlotId::new(1578);
    let id = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        actor,
        UnitId::NONE,
        center,
        String::new(),
    );
    let sites: Vec<_> = w
        .state()
        .board()
        .geometry()
        .city_plots(center)
        .filter(|&p| p != center)
        .take(7)
        .collect();
    w.edit_city(id, |c| c.population = 7);
    for &plot in &sites {
        w.claim_plot_for_city(id, plot);
        economy::citizens::lock(r, &mut w, id, plot, 1);
    }
    for (losses, remaining) in [(&[2u16][..], 6), (&[1, 1][..], 5)] {
        let mut trial = s.clone();
        let mut w = trial.world_mut(&mut log);
        for &loss in losses {
            crate::progression::religion::benefits::change(r, &mut w, id, |c| c.population -= loss);
        }
        let c = w.state().cities().get(id).unwrap();
        assert_eq!(c.population, 5);
        assert_eq!(c.locked_plots, sites[7 - remaining..]);
        assert_eq!(c.worked_plots, c.locked_plots);
        assert_eq!(
            economy::city_output_whole(r, w.state(), id)[0],
            2 + 2 * remaining as i32
        );
        economy::reassign_citizens(r, &mut w, id);
        let c = w.state().cities().get(id).unwrap();
        assert_eq!(c.locked_plots, sites[2..]);
        assert_eq!(c.worked_plots, c.locked_plots);
    }
}

// T65. The final map identifies Etemenanki at 2606. Supply a second
// site on the capital's floodplain and isolate the reassignment timing.
#[test]
fn gotm_222_losing_wonder_keeps_workers_until_activation() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(74, 46, true, Terrain::Desert),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let kind = r
        .wonders
        .iter()
        .find(|d| d.key == "etemenanki")
        .unwrap()
        .kind;
    let site = PlotId::new(1653);
    let job = PlotId::new(1577);
    w.set_terrain(job, Terrain::Desert, true);
    let [(a, capital), (b, rival)] = [
        (1578, site, Feature::Floodplains),
        (2532, PlotId::new(2606), Feature::Marsh),
    ]
    .map(|(center, plot, feature)| {
        let owner = w.add_player(Player::new(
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
        w.player_mut(owner).unwrap().insert_tech(i.writing);
        w.set_terrain(plot, Terrain::Grassland, false);
        w.set_feature(plot, feature);
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
        order(&mut w, id, ProductionItem::Wonder { kind, plot });
        (owner, id)
    });
    let rt = SimRuntime::rebuild(w.state());
    for (credit, loss) in [(0, false), (99, false), (100, true)] {
        let mut branch = w.state().clone();
        let mut deltas = DeltaLog::new();
        let mut trial = branch.world_mut(&mut deltas);
        trial.set_active_player(a);
        economy::credit_production(r, &mut trial, &rt, capital, credit);
        trial.set_active_player(b);
        economy::credit_production(r, &mut trial, &rt, rival, 22000);
        let p = trial.state().players().get(a).unwrap();
        assert_eq!(p.wonders_lost_plots.len(), usize::from(loss));
        assert_eq!(
            trial
                .state()
                .cities()
                .get(capital)
                .unwrap()
                .production_salvage,
            if loss { 50 } else { 0 }
        );
    }
    w.set_active_player(a);
    economy::credit_production(r, &mut w, &rt, capital, 16199);
    assert_eq!(w.state().cities().get(capital).unwrap().worked_plots, [job]);
    w.set_active_player(b);
    economy::credit_production(r, &mut w, &rt, rival, 22000);
    assert_eq!(w.state().wonder_city(kind), Some(rival));
    let c = w.state().cities().get(capital).unwrap();
    assert!(c.wonder_districts.is_empty());
    assert_eq!(c.production_salvage, 8050);
    assert_eq!(c.worked_plots, [job]);
    w.set_active_player(a);
    w.player_mut(a).unwrap().insert_tech(i.pottery);
    order(&mut w, capital, ProductionItem::Building(i.granary));
    let rt = SimRuntime::rebuild(w.state());
    economy::settle_city_activation(r, &mut w, &rt, capital);
    let c = w.state().cities().get(capital).unwrap();
    assert_eq!(c.production_salvage, 0);
    assert_eq!(c.worked_plots, [site]);
    assert_eq!(c.food_stored, 100);
}

#[test]
fn gotm_222_first_activation_allocates_even_without_strategic_deposits() {
    let (r, i) = stock_rules();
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
    w.player_mut(actor).unwrap().set_leader(Some(Leader::Shaka));
    let found = |w: &mut c6_state::WorldMut<'_>, n| {
        crate::lifecycle::apply_found_city(
            r,
            i,
            w,
            actor,
            UnitId::NONE,
            PlotId::new(n),
            String::new(),
        )
    };
    found(&mut w, 1578);
    found(&mut w, 1510);
    w.player_mut(actor).unwrap().free_luxuries_mut().extend([
        (i.wine, 1),
        (i.silk, 1),
        (
            r.resources.iter().find(|d| d.key == "marble").unwrap().kind,
            1,
        ),
        (
            r.resources.iter().find(|d| d.key == "coffee").unwrap().kind,
            1,
        ),
    ]);
    economy::reconcile_luxury_amenities(r, &mut w);
    let city = found(&mut w, 1798);
    assert_eq!(economy::city_net_amenities(r, w.state(), city), -1);
    let before = economy::growth_forecast(r, w.state(), city).unwrap();
    economy::collect_strategic_resources(r, &mut w, actor);
    assert_eq!(economy::city_net_amenities(r, w.state(), city), 3);
    let after = economy::growth_forecast(r, w.state(), city).unwrap();
    assert_eq!(before.surplus_q8, after.surplus_q8);
    assert!(before.change_q8 < after.change_q8);
}
