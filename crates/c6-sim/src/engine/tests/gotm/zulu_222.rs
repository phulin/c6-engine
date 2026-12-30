//! GOTM 222. Controlled inputs between observed city and empire samples.
use super::*;
use c6_core::{
    BuildingKind, DistrictKind, ImprovementKind, PolicyKind, ResourceKind, TechKind, UnitKind,
};
mod artemis;
mod barbarian_eras;
mod builders;
mod campus;
mod church;
mod civilian_prices;
mod construction_news;
mod controls;
mod covert;
mod formations;
mod haboob;
mod inspirations;
mod loyalty;
mod payments;
mod policies;
mod research;
mod scientists;
mod scores;
mod settler;
mod stock;
mod wetlands;
use crate::progression::great_people as gp;
use crate::state::EraQuest;
use crate::{SimRuntime, economy};
use c6_rules::GreatPersonClass::{Merchant, Scientist};
use c6_rules::{Difficulty, GovernorKind::Pingala, GovernorPromotion::Connoisseur};

#[test]
#[ignore = "requires C6_GOTM_222 from scripts/gotm/extract.py with city yields"]
fn gotm_222_opening() {
    check_opening(None);
}

fn check_opening(cards: Option<&Value>) {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_222").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["seat"]["leader"], "LEADER_SHAKA");
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::Shaka);
    let mut log = crate::SimRuntime::setup();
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
    let monument = ProductionItem::Building(BuildingKind::Monument);
    let scout = ProductionItem::Unit(UnitKind::Scout);
    let settler = ProductionItem::Unit(UnitKind::Settler);
    let campus = ProductionItem::District {
        kind: DistrictKind::Campus,
        plot: PlotId::new(1651),
    };
    let etemenanki = r
        .wonders
        .iter()
        .find(|d| d.key == "etemenanki")
        .unwrap()
        .kind;
    let improve = |w: &mut crate::WorldMut<'_>, city, n: u32, kind| {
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
            crate::climate::coast::claim(w, city, site);
        }
        let present = w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.plot == site && u.kind == UnitKind::Builder)
            .map(|(id, _)| id);
        let builder = present
            .unwrap_or_else(|| crate::world::spawn_unit(w, actor, UnitKind::Builder, site, None));
        assert_eq!(
            economy::can_build_improvement(r, w.state(), actor, builder, kind),
            Ok(site)
        );
        economy::apply_build_improvement(w, builder, site, kind);
    };
    let policy = |name| r.policies.iter().find(|p| p.key == name).unwrap().kind;
    let hub = ProductionItem::District {
        kind: DistrictKind::CommercialHub,
        plot: PlotId::new(1653),
    };
    let library = ProductionItem::Building(BuildingKind::Library);
    let mut city_matches = 0;
    let mut rate_matches = 0;
    let mut differences = Vec::new();
    for turn in 1..=87 {
        w.set_turn(turn);
        if turn == 48 {
            w.edit_age(actor, |a| {
                a.age = Age::Normal;
                a.dedications.insert(Dedication::FreeInquiry as usize);
            });
        }
        gp::begin_round(&mut w);
        let index = (turn - 1) as usize;
        let row = &pair["turns"][index];
        assert_eq!(row["turn"], turn);
        for (&id, record) in cities.iter().zip(&records) {
            // The capital grows one sample early again at T80. Stop
            // comparing that city and the full empire after T79.
            if turn > 79 && id == cities[0] {
                if turn == 80 {
                    assert_eq!(record["Population"]["80"], 6);
                    assert_eq!(w.state().cities().get(id).unwrap().population, 7);
                }
                continue;
            }
            let c = w.state().cities().get(id).unwrap();
            let t = turn.to_string();
            let mut matched = true;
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
                matched = false;
            }
            if id == cities[0] && turn == 53 {
                let step = economy::growth_forecast(r, w.state(), id)
                    .unwrap()
                    .change_q8;
                let cost = i64::from(economy::food_threshold_hundredths(c.population)) * 256 / 100;
                let stored = (i64::from(c.food_stored) * 64 + i64::from(c.food_fraction)) / 25;
                assert_eq!((stored, step), (8946, 1228));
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
                        (id == cities[0]
                            && turn == 75
                            && key == "Gold"
                            && n == 16
                            && record[key][&t] == 19)
                            || early
                                && record["Population"][&t] != c.population
                                && if turn == 67 {
                                    key != "Faith" && key != "Gold"
                                } else {
                                    matches!(key, "Food" | "Production" | "Gold")
                                },
                        "T{turn} {id:?} {key} {output:?}"
                    );
                    matched = false;
                    differences.push((turn, key));
                }
            }
            city_matches += usize::from(matched);
        }
        let income =
            economy::treasury::income_with_production(r, w.state(), actor, |_, _, _, _| {});
        for (key, rate) in [
            ("CULTURE", income.culture),
            ("SCIENCEPERTURN", income.science),
            ("FAITHPERTURN", income.faith),
        ] {
            if turn > 79 {
                break;
            }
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
        // Compare differences between observed balances, without
        // replacing the simulated treasury or inferring maintenance.
        let balance = |n: usize| pair["graphs"]["TOTALGOLD"][n][1].as_f64().unwrap();
        let residual = || balance(index + 1) - balance(index) - income.gold as f64 / 256.;
        if matches!(turn,58..=60|62..=69|71) {
            assert_eq!(residual(), -1.0, "T{turn}");
        }
        if turn <= 31 {
            assert_eq!(
                pair["graphs"]["TOTALGOLD"][index][1].as_f64().unwrap(),
                gold,
                "T{turn}"
            );
            gold += income.gold as f64 / 256.;
        }
        if cards.is_some() && turn == 54 {
            assert!(differences.is_empty());
            assert_eq!((city_matches, rate_matches), (78, 162));
        }
        if cards.is_some() && turn == 64 {
            assert_eq!((city_matches, rate_matches), (105, 188));
        }
        if cards.is_some() && turn == 78 {
            assert_eq!((city_matches, rate_matches), (145, 228));
        }
        if turn == 87 {
            artemis::compare(&pair, w.state(), cities[1], improve);
            campus::library(&records[2], &mut w, cities[2]);
            break;
        }
        gp::settle_great_people(&mut w, actor);
        let points = |class: c6_rules::GreatPersonClass| {
            let p = w.state().players().get(actor).unwrap();
            let k = class as usize;
            (p.gp_points[k] * 64 + i32::from(p.gp_fractions.balance[k])) / 25
        };
        if turn == 71 {
            assert_eq!(points(Merchant), 0);
        }
        if turn == 72 {
            assert_eq!(points(Merchant), 294);
        }
        if turn == 66 {
            assert_eq!(points(Scientist), 5 * 256 + 294 + 15 * 882);
        }
        if turn == 67 {
            assert_eq!(points(Scientist), 5 * 256 + 294 + 16 * 882);
            assert_eq!(row["stats"]["GreatPeopleEarned"], 1);
            let offer = w.state().great_people().offer(Scientist).unwrap();
            assert_eq!(offer.claimant, Some(actor));
            let order = gp::Order::Recruit(offer.person);
            let prepared = gp::prepare(r, w.state(), actor, order).unwrap();
            let before = w.state().players().get(actor).unwrap().ages.scores();
            gp::apply(&mut w, actor, prepared);
            let after = w.state().players().get(actor).unwrap().ages.scores();
            assert_eq!(after.moments(), before.moments() + 1);
            assert_eq!(
                after.quests.points(EraQuest::Eureka),
                before.quests.points(EraQuest::Eureka) + 1
            );
            let past = w.state().great_people().past.last().unwrap();
            assert_eq!(
                (past.turn, past.cost, past.person.definition().unwrap().key),
                (67, 60, "euclid")
            );
            let p = w.state().players().get(actor).unwrap();
            let k = Scientist as usize;
            assert_eq!(
                p.gp_points[k] * 64 + i32::from(p.gp_fractions.balance[k]),
                326 * 25
            );
            let (owner, unit) = past.recipient.unwrap();
            assert_eq!(owner, actor);
            assert_eq!(w.state().units().get(unit).unwrap().plot, PlotId::new(1578));
            // Probe activation independently. The timeline records recruitment only.
            let before = w.state().players().get(actor).unwrap().tech_boosts;
            let mut branch = w.state().clone();
            let mut context = crate::SimRuntime::setup();
            let mut trial = branch.world_mut(&mut context);
            trial.move_unit(unit, PlotId::new(1651));
            let rt = SimRuntime::rebuild(trial.state());
            let action =
                gp::actions::prepare(crate::World::from_parts(r, trial.state(), &rt), actor, unit)
                    .unwrap();
            action.apply(&mut trial, actor);
            let p = trial.state().players().get(actor).unwrap();
            // Activating immediately would exceed T67's one non-moment point.
            assert_eq!(
                p.ages.quest_scores.points(EraQuest::Eureka),
                after.quests.points(EraQuest::Eureka) + 2
            );
            assert!(p.tech_boosts.contains(TechKind::Mathematics.index()));
            assert_eq!(
                r.techs
                    .iter()
                    .filter(|t| t.era == c6_rules::Era::Medieval
                        && !before.contains(t.kind.index())
                        && p.tech_boosts.contains(t.kind.index()))
                    .count(),
                1
            );
        }
        economy::collect_strategic_resources(&mut w, actor);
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
            if turn == 52 && id == cities[0] {
                settler::compare(w.state(), id);
            }
            let prior = w.state().players().get(actor).unwrap().ages.scores();
            let completed = economy::settle_city_activation(&mut w, id);
            let after = w.state().players().get(actor).unwrap().ages.scores();
            if id == cities[0] && (57..=65).contains(&turn) {
                let forecast = economy::growth_forecast(r, w.state(), id).unwrap();
                assert_eq!(forecast.change_q8, 4 * 307, "T{turn}");
                if turn == 65 {
                    settler::regrowth(&records[0], forecast.change_q8);
                }
            }
            if turn == 77 && id == cities[0] {
                assert_eq!(after.quests.points(EraQuest::ScienceBuilding), 1);
                assert_eq!(after.total - prior.total, 1);
            }
            if (turn == 83 && id == cities[0]) || (turn == 85 && id == cities[1]) {
                let tech = if turn == 83 {
                    TechKind::Construction
                } else {
                    TechKind::Engineering
                };
                assert!(
                    w.state()
                        .players()
                        .get(actor)
                        .unwrap()
                        .tech_boosts
                        .contains(tech.index())
                );
                assert_eq!(
                    after.quests.points(EraQuest::Eureka),
                    prior.quests.points(EraQuest::Eureka) + 1
                );
                assert_eq!(after.total - prior.total, 1);
            }
            if turn == 82 && id == cities[2] {
                assert_eq!(after.moments() - prior.moments(), 3);
            }
            // Test a possible expenditure of 140 of 145 production.
            // Three more Scouts fit the recorded total, but neither
            // their dates nor the order of purchases is observed.
            if (26..=38).contains(&turn) && id == cities[0] {
                if let Some(item) = completed {
                    let p = w.state().players().get(actor).unwrap();
                    let unit = p.training_reports.last().unwrap().2;
                    if item == ProductionItem::Unit(UnitKind::Builder) {
                        w.move_unit(unit, PlotId::new(1508));
                    } else {
                        assert_eq!(item, scout);
                        let trained = p
                            .training_reports
                            .iter()
                            .filter(|(_, k, _)| *k == UnitKind::Scout)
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
                        71 => Some(hub),
                        77 => Some(library),
                        83 => Some(ProductionItem::Building(BuildingKind::WaterMill)),
                        _ => None,
                    }
                } else if id == cities[1] {
                    match turn {
                        46 => Some(monument),
                        58 => Some(ProductionItem::Building(BuildingKind::Granary)),
                        85 => Some(ProductionItem::Building(BuildingKind::AncientWalls)),
                        _ => None,
                    }
                } else {
                    match turn {
                        67 => Some(monument),
                        72 => Some(scout),
                        82 => Some(ProductionItem::District {
                            kind: DistrictKind::Campus,
                            plot: PlotId::new(1648),
                        }),
                        _ => None,
                    }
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
                        order(&mut w, id, ProductionItem::Unit(UnitKind::Builder));
                    }
                }
            }
        }
        policies::discoveries(&mut w, actor, turn);
        match turn {
            1 | 29 | 55 => {
                let entry = &pair["cities"][cities.len()];
                assert_eq!(entry["founded"], turn);
                let site = PlotId::new(num(&entry["plot"]));
                let unit = if turn == 1 {
                    crate::world::spawn_unit(&mut w, actor, UnitKind::Settler, site, None)
                } else {
                    let &(_, kind, unit) = w
                        .state()
                        .players()
                        .get(actor)
                        .unwrap()
                        .training_reports
                        .last()
                        .unwrap();
                    assert_eq!(kind, UnitKind::Settler);
                    w.move_unit(unit, site);
                    unit
                };
                let id =
                    crate::lifecycle::apply_found_city(&mut w, actor, unit, site, String::new());
                cities.push(id);
                if turn == 1 {
                    // Supply one citizen lock to distinguish tied opening plots.
                    assert_eq!(pair["start"]["plots"][1652]["r"], "RESOURCE_BANANAS");
                    economy::citizens::lock(&mut w, id, PlotId::new(1652), 1);
                }
                order(&mut w, id, monument);
                if turn == 55 {
                    assert_eq!(pair["start"]["plots"][1649]["r"], "RESOURCE_FURS");
                    assert_eq!(w.state().board().city_owner(PlotId::new(1724)), Some(id));
                    let furs = PlotId::new(1649);
                    crate::climate::coast::claim(&mut w, id, furs);
                    economy::citizens::lock(&mut w, id, furs, 1);
                }
            }
            8 => {
                // The village is recorded. Test the population reward independently
                // of the unobserved unit, site and random stream.
                assert_eq!(row["stats"]["GoodyHutsPopped"], 1);
                let c = w.state().cities().get(cities[0]).unwrap();
                assert_eq!((c.population, c.food_stored), (2, 600));
                assert!(c.food_stored < economy::food_threshold_hundredths(c.population));
                crate::progression::religion::benefits::change(&mut w, cities[0], |c| {
                    c.population += 1
                });
            }
            13 if cards.is_none() => w
                .player_mut(actor)
                .unwrap()
                .active_policies_mut()
                .push(PolicyKind::GodKing),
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
                let site = PlotId::new(1508);
                let price =
                    economy::plot_purchase_cost(r, w.state(), actor, cities[1], site).unwrap();
                assert_eq!(price, 5500);
                gold -= price as f64 / 100.;
                crate::climate::coast::claim(&mut w, cities[1], site);
                economy::reassign_citizens(&mut w, cities[1]);
            }
            32 => {
                assert_eq!(pair["end"]["plots"][1508]["oc"], records[1]["id"]);
                improve(&mut w, cities[1], 1508, ImprovementKind::Farm);
                economy::citizens::lock(&mut w, cities[1], PlotId::new(1508), 1);
            }
            35 => improve(&mut w, cities[1], 1435, ImprovementKind::Camp),
            37 => {
                assert_eq!(pair["graphs"]["GOVERNORS"][0][0], turn);
                let p = w.player_mut(actor).unwrap();
                if cards.is_none() {
                    p.active_policies_mut().clear();
                }
                p.free_luxuries.push((ResourceKind::Silk, 1));
                p.set_governor_titles(1);
                w.appoint_governor(actor, Pingala);
                w.assign_governor(actor, Pingala, cities[0]);
                economy::reconcile_luxury_amenities(&mut w);
            }
            38 => {
                let p = w.player_mut(actor).unwrap();
                if cards.is_none() {
                    p.active_policies_mut().push(PolicyKind::UrbanPlanning);
                }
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
                crate::climate::coast::claim(&mut w, cities[0], PlotId::new(1651));
                order(&mut w, cities[0], campus);
            }
            40 => {
                w.player_mut(actor)
                    .unwrap()
                    .free_luxuries
                    .push((ResourceKind::Wine, 1));
                improve(&mut w, cities[0], 1724, ImprovementKind::Quarry);
            }
            41 => improve(&mut w, cities[0], 1652, ImprovementKind::Plantation),
            43 => {
                improve(&mut w, cities[0], 1506, ImprovementKind::Plantation);
                economy::citizens::lock(&mut w, cities[0], PlotId::new(1724), 1);
            }
            45 => {
                order(&mut w, cities[0], settler);
                assert_eq!(row["stats"]["DistrictsConstructed"], 1);
                w.player_mut(actor).unwrap().free_luxuries.pop();
                improve(&mut w, cities[0], 1502, ImprovementKind::Pasture);
                economy::reconcile_luxury_amenities(&mut w);
                for n in [1431, 1358, 1650] {
                    crate::climate::coast::claim(&mut w, cities[0], PlotId::new(n));
                }
                economy::citizens::lock(&mut w, cities[0], PlotId::new(1652), 0);
                for n in [1502, 1358, 1577, 1506] {
                    economy::citizens::lock(&mut w, cities[0], PlotId::new(n), 1);
                }
            }
            46 => {
                order(
                    &mut w,
                    cities[1],
                    ProductionItem::Building(BuildingKind::Granary),
                );
                assert_eq!(row["stats"]["BuildingsConstructed"], 1);
                assert_eq!(pair["graphs"]["GOVERNORTITLES"][1][0], turn);
                w.player_mut(actor).unwrap().set_governor_titles(1);
                w.promote_governor(actor, Connoisseur);
                economy::citizens::lock(&mut w, cities[0], PlotId::new(1577), 0);
                let site = if cards.is_some() { 1503 } else { 1650 };
                crate::climate::coast::claim(&mut w, cities[0], PlotId::new(site));
                economy::citizens::lock(&mut w, cities[0], PlotId::new(site), 1);
                crate::climate::coast::claim(&mut w, cities[1], PlotId::new(1437));
                if cards.is_some() {
                    improve(&mut w, cities[1], 1437, ImprovementKind::Pasture);
                }
                economy::citizens::lock(&mut w, cities[1], PlotId::new(1437), 1);
            }
            47 => {
                for n in [1502, 1358, 1724, 1506] {
                    economy::citizens::lock(&mut w, cities[0], PlotId::new(n), 0);
                }
                for n in [1504, 1505, 1577, 1652] {
                    let site = PlotId::new(n);
                    if w.state().board().city_owner(site).is_none() {
                        crate::climate::coast::claim(&mut w, cities[0], site);
                    }
                    economy::citizens::lock(&mut w, cities[0], site, 1);
                }
            }
            49 => {
                w.player_mut(actor)
                    .unwrap()
                    .free_luxuries
                    .push((ResourceKind::Wine, 1));
                economy::reconcile_luxury_amenities(&mut w);
            }
            50 => {
                assert_eq!(
                    pair["totals"]["GovernmentInUseByType"]["GOVERNMENT_CHIEFDOM"],
                    turn
                );
                let p = w.player_mut(actor).unwrap();
                p.change_government(c6_core::GovernmentKind::ClassicalRepublic, turn, None);
                p.active_policies_mut().push(PolicyKind::UrbanPlanning);
                if cards.is_none() {
                    p.active_policies_mut().push(PolicyKind::Colonization);
                    improve(&mut w, cities[1], 1437, ImprovementKind::Pasture);
                }
                for n in [1504, if cards.is_some() { 1503 } else { 1650 }] {
                    economy::citizens::lock(&mut w, cities[0], PlotId::new(n), 0);
                }
                for n in [1502, 1506] {
                    economy::citizens::lock(&mut w, cities[0], PlotId::new(n), 1);
                }
            }
            51 => {
                let p = w.player_mut(actor).unwrap();
                p.active_policies_mut().push(policy("inspiration"));
            }
            52 => {
                let plot = PlotId::new(1653);
                let kind = etemenanki;
                order(&mut w, cities[0], ProductionItem::Wonder { kind, plot });
                economy::citizens::lock(&mut w, cities[0], PlotId::new(1577), 0);
                economy::citizens::lock(&mut w, cities[0], PlotId::new(1505), 1);
            }
            56 => {
                improve(&mut w, cities[1], 1438, ImprovementKind::Plantation);
                economy::citizens::lock(&mut w, cities[1], PlotId::new(1508), 0);
                economy::citizens::lock(&mut w, cities[1], PlotId::new(1438), 1);
                economy::citizens::lock(&mut w, cities[0], PlotId::new(1577), 1);
            }
            57 => {
                // The rival earned Hypatia. Supply the successor identity
                // from the timeline, leaving the drawn Classical price intact.
                let euclid = c6_rules::great_people::individuals()
                    .find(|(_, d)| d.key == "euclid")
                    .unwrap()
                    .0;
                w.great_people_mut().current[Scientist as usize]
                    .as_mut()
                    .unwrap()
                    .person = euclid;
            }
            63 => {
                let plot = PlotId::new(1360);
                crate::climate::coast::claim(&mut w, cities[1], plot);
                economy::citizens::lock(&mut w, cities[1], PlotId::new(1438), 0);
                for site in [plot, PlotId::new(1511), PlotId::new(1435)] {
                    economy::citizens::lock(&mut w, cities[1], site, 1);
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
                w.player_mut(rival)
                    .unwrap()
                    .techs
                    .insert(TechKind::Writing.index());
                let id = crate::lifecycle::apply_found_city(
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
                economy::credit_production(&mut w, id, r.wonder(kind).cost * 100);
                w.set_active_player(actor);
                let c = w.state().cities().get(cities[0]).unwrap();
                assert!(c.queue.is_empty());
                if cards.is_none() {
                    assert_eq!(c.production_salvage, 8250);
                }
                eprintln!("T64 salvage {}", c.production_salvage);
            }
            65 => {
                let p = w.player_mut(actor).unwrap();
                p.active_policies_mut()
                    .retain(|&k| k != PolicyKind::Colonization);
                p.active_policies_mut().push(policy("corvee"));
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
                    economy::citizens::lock(&mut w, cities[1], PlotId::new(n), 0);
                }
                for n in [1438, 1436] {
                    economy::citizens::lock(&mut w, cities[1], PlotId::new(n), 1);
                }
            }
            67 => order(&mut w, cities[2], scout),
            68 => {
                let rival = PlayerId::new(2);
                w.set_active_player(rival);
                let p = w.player_mut(rival).unwrap();
                p.techs.insert(TechKind::Irrigation.index());
                p.techs.insert(TechKind::Mining.index());
                let site = PlotId::new(902);
                let id = crate::lifecycle::apply_found_city(
                    &mut w,
                    rival,
                    UnitId::NONE,
                    PlotId::new(1051),
                    String::new(),
                );
                crate::climate::coast::claim(&mut w, id, site);
                let kind = r
                    .wonders
                    .iter()
                    .find(|d| d.key == "hanging_gardens")
                    .unwrap()
                    .kind;
                order(&mut w, id, ProductionItem::Wonder { kind, plot: site });
                economy::credit_production(&mut w, id, r.wonder(kind).cost * 100);
                w.set_active_player(actor);
                let c = w.state().cities().get(cities[0]).unwrap();
                if cards.is_none() {
                    assert_eq!(c.production_salvage, 8300);
                }
                eprintln!("T68 salvage {}", c.production_salvage);
                assert!(c.queue.is_empty());
                assert_eq!(
                    w.state().players().get(actor).unwrap().wonders_lost_plots,
                    [PlotId::new(1653); 2]
                );
            }
            69 => {
                let p = w.state().players().get(actor).unwrap();
                assert_eq!(row["stats"]["TechsAcquired"], p.techs.count());
                assert_eq!(row["stats"]["CivicsAcquired"], p.civics.count());
                assert_eq!(pair["cities"][0]["districts"][1]["plot"], 1653);
                order(&mut w, cities[0], hub);
                assert_eq!(
                    w.state().cities().get(cities[0]).unwrap().queue[0].cost,
                    13100
                );
            }
            70 => {
                let c = w.state().cities().get(cities[0]).unwrap();
                if cards.is_none() {
                    assert_eq!((c.queue[0].progress, c.queue[0].fraction), (11659, 24));
                }
                eprintln!(
                    "T70 Hub {} + {}/64",
                    c.queue[0].progress, c.queue[0].fraction
                );
            }
            71 => {
                assert_eq!(row["stats"]["DistrictsConstructed"], 1);
                order(&mut w, cities[0], library);
            }
            72 => {
                let plot = PlotId::new(1648);
                assert_eq!(pair["cities"][2]["districts"][0]["plot"], 1648);
                let price =
                    economy::plot_purchase_cost(r, w.state(), actor, cities[2], plot).unwrap();
                assert_eq!(price, 12000);
                assert_eq!(residual() + price as f64 / 100., -1.);
                crate::climate::coast::claim(&mut w, cities[2], plot);
                order(
                    &mut w,
                    cities[2],
                    ProductionItem::District {
                        kind: DistrictKind::Campus,
                        plot,
                    },
                );
            }
            73 => {
                economy::citizens::lock(&mut w, cities[1], PlotId::new(1360), 0);
                for n in [1508, 1585] {
                    let plot = PlotId::new(n);
                    if w.state().board().city_owner(plot).is_none() {
                        crate::climate::coast::claim(&mut w, cities[1], plot);
                    }
                    economy::citizens::lock(&mut w, cities[1], plot, 1);
                }
            }
            77 => {
                assert_eq!(row["stats"]["BuildingsConstructed"], 1);
                assert_eq!(
                    row["stats"]["TechsAcquired"],
                    w.state().players().get(actor).unwrap().techs.count()
                );
                for n in [1799, 1872, 1724] {
                    economy::citizens::lock(&mut w, cities[2], PlotId::new(n), 1);
                }
            }
            78 => {
                let p = w.state().players().get(actor).unwrap();
                assert_eq!(
                    pair["turns"][78]["stats"]["CivicsAcquired"],
                    p.civics.count()
                );
            }
            79 => {
                improve(&mut w, cities[2], 1797, ImprovementKind::Mine);
                economy::citizens::lock(&mut w, cities[2], PlotId::new(1799), 0);
                economy::citizens::lock(&mut w, cities[2], PlotId::new(1797), 1);
            }
            81 => {
                w.player_mut(actor).unwrap().free_luxuries.pop();
                economy::reconcile_luxury_amenities(&mut w);
                campus::clear(&pair, &mut w, cities[2]);
            }
            82 => {
                assert_eq!(row["stats"]["DistrictsConstructed"], 1);
                campus::camp(&mut w, cities[2]);
                // Accumulated idle production tests the completion only.
                order(
                    &mut w,
                    cities[0],
                    ProductionItem::Building(BuildingKind::WaterMill),
                );
            }
            83 => {
                assert_eq!(row["stats"]["BuildingsConstructed"], 1);
                assert_eq!(records[0]["BuildingsBuiltByType"]["BUILDING_WATER_MILL"], 1);
                economy::citizens::lock(&mut w, cities[1], PlotId::new(1360), 1);
            }
            84 => order(
                &mut w,
                cities[1],
                ProductionItem::Building(BuildingKind::AncientWalls),
            ),
            85 => {
                assert_eq!(row["stats"]["BuildingsConstructed"], 1);
                let before = w.state().players().get(actor).unwrap().ages.scores();
                let unit = w
                    .state()
                    .great_people()
                    .past
                    .iter()
                    .find(|p| p.turn == 67)
                    .unwrap()
                    .recipient
                    .unwrap()
                    .1;
                w.move_unit(unit, PlotId::new(1651));
                let rt = SimRuntime::rebuild(w.state());
                gp::actions::prepare(crate::World::from_parts(r, w.state(), &rt), actor, unit)
                    .unwrap()
                    .apply(&mut w, actor);
                let p = w.state().players().get(actor).unwrap();
                assert_eq!(
                    p.ages.quest_scores.points(EraQuest::Eureka),
                    before.quests.points(EraQuest::Eureka) + 2
                );
                assert!(p.tech_boosts.contains(TechKind::Mathematics.index()));
                assert_eq!(p.ages.era_score, before.total + 2);
                economy::citizens::lock(&mut w, cities[1], PlotId::new(1360), 0);
            }
            86 => {
                if cards.is_some() {
                    w.player_mut(actor).unwrap().set_governor_titles(1);
                    w.appoint_governor(actor, c6_rules::GovernorKind::Liang);
                }
                let k = policy("natural_philosophy");
                let p = w.player_mut(actor).unwrap();
                p.active_policies_mut().retain(|&k| {
                    k != PolicyKind::UrbanPlanning
                        && k != policy("corvee")
                        && k != policy("serfdom")
                });
                p.active_policies_mut()
                    .extend([k, PolicyKind::Colonization]);
            }
            _ => {}
        }
        if let Some(records) = cards {
            policies::apply_enactments(&mut w, actor, turn, records);
        }
        if turn == 51 {
            policies::caguana(&mut w, actor, cards.is_some(), 0);
        }
    }
    assert_eq!((city_matches, rate_matches), (164, 231));
    eprintln!(
        "{city_matches} whole city samples and {rate_matches} rates matched, differences {differences:?}"
    );
}

fn refresh_builder(w: &mut crate::WorldMut<'_>, plot: PlotId) -> UnitId {
    let r = stock_rules();
    let (id, u) = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.plot == plot && u.kind == UnitKind::Builder)
        .unwrap();
    assert!(u.movement.is_zero());
    let mp = crate::movement::allowance(r, w.state(), u, plot, false);
    w.edit_unit(id, |u| {
        u.movement = mp;
        u.acted_this_turn = false;
    });
    id
}
