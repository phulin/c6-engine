//! Observations, not commands. See scripts/gotm/218.md.
use super::*;
use crate::lifecycle::apply_found_city;
use c6_core::{CityId, PlotId, UnitId};
use c6_rules::{Leader, Terrain, stock_rules};
use crate::state::{Board, Player};
use serde_json::Value;

fn number(v: &Value) -> u32 {
    v.as_u64().unwrap().try_into().unwrap()
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_observed_scores() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    assert_eq!(d["seat"]["leader"], "LEADER_GITARJA");
    assert!(d["religion_turn"].is_null());
    let cities = d["cities"].as_array().unwrap();
    assert_eq!(cities.len(), 37);
    let transient = cities.iter().find(|c| c["uid"] == 91).unwrap();
    assert_eq!(transient["id"], 2359313);
    assert_eq!(transient["plot"], 2332);
    assert_eq!(transient["founded"], 135);
    assert!(transient["population"].as_object().unwrap().is_empty());
    assert!(transient["pop"].is_null());
    assert_eq!(cities.iter().filter(|c| c["pop"].is_number()).count(), 27);

    let (r, ids) = stock_rules();
    let board = &d["start"];
    let width = number(&board["width"]).try_into().unwrap();
    let height = number(&board["height"]).try_into().unwrap();
    let mut game = GameState::new(
        1,
        1,
        500,
        Board::new(
            width,
            height,
            board["wrap"].as_bool().unwrap(),
            Terrain::Grassland,
        ),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = game.world_mut(&mut context);
    let owner = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        usize::from(width) * usize::from(height),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        ids.chiefdom,
    ));
    w.player_mut(owner)
        .unwrap()
        .set_leader(Some(Leader::Gitarja));

    let rows = d["turns"].as_array().unwrap();
    assert_eq!(rows.len(), 147);
    let mut active: Vec<(u32, CityId)> = vec![];
    let mut observations = 0;
    let mut scores = 0;
    let first_capture = rows
        .iter()
        .find(|row| row["stats"]["CitiesConquered"].is_number())
        .unwrap();
    let losses = district_departures(&d);
    for (index, row) in rows.iter().enumerate() {
        let turn = number(&row["turn"]);
        assert_eq!(turn as usize, index + 1);
        let roster = row["roster"].as_array().unwrap();
        active.retain(|&(id, city)| {
            if roster.iter().any(|k| *k == id) {
                return true;
            }
            w.remove_city(city).unwrap();
            false
        });
        // Populate a controlled scoring fixture. Adding or removing a row
        // says nothing about how this player gained or lost the center.
        for c in cities {
            let Some(pop) = c["population"].get(turn.to_string()) else {
                continue;
            };
            let id = number(&c["id"]);
            let city = match active.iter().find(|(key, _)| *key == id) {
                Some(&(_, city)) => city,
                None => {
                    let city = apply_found_city(
                        r,
                        ids,
                        &mut w,
                        owner,
                        UnitId::NONE,
                        PlotId::new(number(&c["plot"])),
                        String::new(),
                    );
                    active.push((id, city));
                    city
                }
            };
            let i = roster.iter().position(|k| *k == id).unwrap();
            assert_eq!(&row["population"][i], pop);
            w.edit_city(city, |city| {
                city.population = number(pop).try_into().unwrap()
            });
            observations += 1;
        }
        let live = live_score(r, w.state(), owner);
        assert_eq!(live.cities, number(&row["cities"]));
        assert_eq!(
            live.population,
            row["population"]
                .as_array()
                .unwrap()
                .iter()
                .map(number)
                .sum::<u32>()
        );
        // The last two city snapshots are identical. The T146 score
        // was frozen before those final conquests and growth.
        if turn != 146 {
            // The graph includes restored specialties but omits centers,
            // wonder sites and the captured Aqueduct. Per-city building
            // stocks include inherited buildings and exclude wonders.
            let count = |key: &str| {
                d["graphs"][key]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|p| number(&p[0]) < turn)
                    .map(|p| {
                        let n = p[1].as_f64().unwrap();
                        assert_eq!(n.fract(), 0.0);
                        n as u32
                    })
                    .sum::<u32>()
            };
            let wonders = number(&row["WondersConstructed"]);
            let buildings = number(&row["BuildingsConstructed"]) + wonders;
            if turn <= number(&first_capture["turn"]) {
                assert_eq!(buildings, count("TOTALBUILDINGSBUILT"));
                assert_eq!(wonders, number(&row["wonders"]));
            }
            let score = ScoreBreakdown {
                cities: live.cities,
                population: live.population,
                specialty_districts: count("TOTALDISTRICTSBUILT")
                    - losses
                        .iter()
                        .filter(|(t, _)| *t < turn)
                        .map(|(_, n)| *n)
                        .sum::<u32>(),
                buildings,
                wonders,
                great_people: number(&row["people"]),
                technologies: number(&row["techs"]),
                civics: number(&row["civics"]),
                era_score: number(&row["era"]),
                ..Default::default()
            };
            assert_eq!(score.total(), number(&row["score"]) as i32, "turn {turn}");
            scores += 1;
        } else {
            assert_eq!(row["score"], 1144);
            for key in [
                "population",
                "roster",
                "BuildingsConstructed",
                "WondersConstructed",
            ] {
                assert_eq!(row[key], rows[index + 1][key]);
            }
        }
    }
    assert_eq!((observations, scores), (1057, 146));
}

// Use the receiving seats' own district credits, independent of score.
// See scripts/gotm/218.md for the interval matches and two razings.
fn district_departures(d: &Value) -> [(u32, u32); 9] {
    let event = |key: &str, turn: u32, seat: u32| {
        d["ownership"][key]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["turn"] == turn && e["seat"] == seat)
            .unwrap()["count"]
            .as_i64()
            .unwrap()
    };
    let districts = |turn, seat| u32::try_from(event("TOTALDISTRICTSBUILT", turn, seat)).unwrap();
    let entities = d["city_entities"].as_array().unwrap();
    let city = |uid: u32| entities.iter().find(|c| c["uid"] == uid).unwrap();
    let gifted = city(63);
    assert_eq!(event("TOTALCITIESLOST", 111, 11), 1);
    assert_eq!(gifted["owner"], 3);
    assert_eq!(gifted["plot"], 1978);
    assert_eq!(gifted["Population"], serde_json::json!({"112":6,"113":6}));
    assert_eq!(gifted["DistrictsConstructed"]["112"], districts(111, 3) + 1);
    assert_eq!(gifted["BuildingsConstructed"]["112"], 3);
    assert_eq!(districts(111, 0), districts(111, 3));
    assert_eq!(districts(113, 62), districts(111, 3));
    for (turn, seat, plot) in [(114, 11, 1978usize), (135, 3, 1882), (140, 15, 3304)] {
        assert_eq!(event("TOTALCITIESLOST", turn, seat), -1);
        assert_eq!(d["end"]["plots"][plot]["saved_owner"], seat);
    }
    // The last 3510 record ends the turn a Free City is captured
    // and razed. Count both handoffs, including the brief recapture.
    assert_eq!(city(83)["plot"], 3510);
    assert_eq!(city(83)["DistrictsConstructed"]["131"], 2);
    assert_eq!(event("TOTALCITIESLOST", 131, 62), 1);
    assert_eq!(event("TOTALCITIESDESTROYED", 131, 62), 1);
    let razed = city(28);
    assert_eq!(event("TOTALCITIESDESTROYED", 136, 2), 1);
    assert_eq!(razed["owner"], 2);
    assert_eq!(razed["plot"], 2455);
    assert_eq!(razed["BuildingsBuiltByType"]["BUILDING_LIGHTHOUSE"], 1);
    assert_eq!(razed["BuildingsBuiltByType"]["BUILDING_ARMORY"], 1);
    let specialties = number(&razed["DistrictsConstructed"]["136"])
        - 1
        - number(&razed["WondersConstructed"]["136"]);
    assert_eq!(specialties, 2);
    [
        (111, districts(111, 3)),
        (114, districts(114, 11)),
        (125, districts(125, 62)),
        (128, districts(128, 62)),
        (129, districts(129, 62)),
        (131, districts(131, 62)),
        (131, number(&city(83)["DistrictsConstructed"]["131"]) - 1),
        (136, specialties),
        (140, districts(140, 15)),
    ]
}
