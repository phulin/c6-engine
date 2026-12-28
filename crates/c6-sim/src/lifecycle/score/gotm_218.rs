//! Observations, not commands. See scripts/gotm/218.md.
use super::*;
use crate::lifecycle::apply_found_city;
use c6_core::{CityId, PlotId, UnitId};
use c6_rules::{Leader, Terrain, stock_rules};
use c6_state::{Board, DeltaLog, Player};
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
    let mut log = DeltaLog::new();
    let mut w = game.world_mut(&mut log);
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
    let mut district_history_complete = true;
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
        if district_history_complete {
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
                    .sum()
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
                specialty_districts: count("TOTALDISTRICTSBUILT"),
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
            // A conquest without a matching successor population record
            // can credit districts that no longer belong to this player.
            if let Some(taken) = row["stats"]["CitiesConquered"].as_u64() {
                let observed = cities
                    .iter()
                    .filter(|c| c["founded"].is_null() && c["appeared"] == turn)
                    .count();
                district_history_complete = observed == taken as usize;
            }
        }
    }
    assert_eq!((observations, scores), (1057, 111));
}
