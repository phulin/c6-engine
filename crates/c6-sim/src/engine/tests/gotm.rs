//! Ordered settlement observations from scripts/gotm/extract.py.
use super::*;
use c6_core::{Direction, NaturalWonderKind, PlotId};
use c6_rules::{Age, Dedication, Feature, Leader, Terrain};
use c6_state::{Board, Player};
use serde_json::Value;

fn num(v: &Value) -> u32 {
    v.as_u64().unwrap().try_into().unwrap()
}

fn opening(pair: &Value, leader: Leader) -> GameState {
    load_map(pair, "start", leader)
}

fn load_map(pair: &Value, snapshot: &str, leader: Leader) -> GameState {
    let (r, ids) = stock_rules();
    let map = &pair[snapshot];
    let width = num(&map["width"]);
    let height = num(&map["height"]);
    let plots = map["plots"].as_array().unwrap();
    assert_eq!(width * height, plots.len() as u32);
    let board = Board::new(
        width.try_into().unwrap(),
        height.try_into().unwrap(),
        map["wrap"].as_bool().unwrap(),
        Terrain::Grassland,
    );
    let mut state = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for (i, p) in plots.iter().enumerate() {
        assert_eq!(
            (num(&p["x"]), num(&p["y"])),
            (i as u32 % width, i as u32 / width)
        );
        let q = PlotId::new(i as u32);
        let key = p["t"].as_str().unwrap();
        let terrain = match key.trim_end_matches("_HILLS") {
            "TERRAIN_GRASS" => Terrain::Grassland,
            "TERRAIN_PLAINS" => Terrain::Plains,
            "TERRAIN_DESERT" => Terrain::Desert,
            "TERRAIN_TUNDRA" => Terrain::Tundra,
            "TERRAIN_SNOW" => Terrain::Snow,
            "TERRAIN_COAST" => Terrain::Coast,
            "TERRAIN_OCEAN" => Terrain::Ocean,
            t if t.ends_with("_MOUNTAIN") => Terrain::Mountain,
            t => panic!("unknown terrain {t}"),
        };
        w.set_terrain(q, terrain, key.ends_with("_HILLS"));
        let feature = match p["f"].as_str() {
            None if p["lk"] == true => Feature::Lake,
            None => Feature::None,
            Some("FEATURE_FOREST") => Feature::Woods,
            Some("FEATURE_BURNING_JUNGLE") => Feature::BurningRainforest,
            Some("FEATURE_JUNGLE") => Feature::Rainforest,
            Some("FEATURE_MARSH") => Feature::Marsh,
            Some("FEATURE_ICE") => Feature::Ice,
            Some("FEATURE_OASIS") => Feature::Oasis,
            Some("FEATURE_REEF") => Feature::Reef,
            Some("FEATURE_GEOTHERMAL_FISSURE") => Feature::GeothermalFissure,
            Some("FEATURE_VOLCANO") => Feature::Volcano,
            Some("FEATURE_VOLCANIC_SOIL") => Feature::VolcanicSoil,
            Some(t) if t.starts_with("FEATURE_FLOODPLAINS") => Feature::Floodplains,
            Some(t) => {
                let name = match t {
                    "FEATURE_DEVILSTOWER" => "Mato Tipila",
                    "FEATURE_VESUVIUS" => "Mount Vesuvius",
                    "FEATURE_EVEREST" => "Mount Everest",
                    "FEATURE_IKKIL" => "Ik-Kil",
                    "FEATURE_BARRIER_REEF" => "Great Barrier Reef",
                    "FEATURE_GIANTS_CAUSEWAY" => "Giant's Causeway",
                    "FEATURE_LYSEFJORDEN" => "Lysefjord",
                    "FEATURE_EYJAFJALLAJOKULL" => "Eyjafjallajökull",
                    _ => &t.trim_start_matches("FEATURE_").replace('_', " "),
                };
                let index = r
                    .natural_wonders
                    .iter()
                    .position(|d| d.name.eq_ignore_ascii_case(name))
                    .unwrap_or_else(|| panic!("unknown feature {t}"));
                w.set_natural_wonder(q, NaturalWonderKind::new(index as u16));
                Feature::None
            }
        };
        w.set_feature(q, feature);
        for (bit, dir) in [
            (1, Direction::East),
            (2, Direction::SouthEast),
            (4, Direction::SouthWest),
        ] {
            if num(&p["rv"]) & bit != 0 {
                w.set_river(q, dir);
            }
        }
    }
    for _ in 0..num(&pair["seat"]["players"]) {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            plots.len(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
    }
    w.player_mut(PlayerId::new(0))
        .unwrap()
        .set_leader(Some(leader));
    state
}

fn replay(pair: &Value, mut state: GameState, exploration: bool) -> Vec<(u32, u32, u16, u32)> {
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let mut last = 0;
    let mut count = 0;
    let mut inserted = 0;
    let mut compared = 0;
    let mut differences = vec![];
    let cities = pair["cities"].as_array().unwrap();
    let until = cities
        .iter()
        .rposition(|c| c["founded"].is_number())
        .unwrap();
    for c in &cities[..=until] {
        let turn = num(&c["appeared"]);
        let plot = PlotId::new(num(&c["plot"]));
        assert!(turn >= last && turn < num(&pair["end"]["turn"]));
        last = turn;
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.set_turn(turn);
        // Keep acquired sites as spacing obstacles. Reacquisitions
        // do not establish additional centers.
        if c["founded"].is_null() {
            if w.state().city_at_plot(plot).is_none() {
                crate::lifecycle::apply_found_city(
                    r,
                    ids,
                    &mut w,
                    actor,
                    UnitId::NONE,
                    plot,
                    String::new(),
                );
                inserted += 1;
            }
            continue;
        }
        assert_eq!(c["founded"], turn);
        if exploration && turn >= 139 {
            w.edit_age(actor, |a| {
                a.age = Age::Golden;
                a.dedications.insert(Dedication::HicSuntDracones as usize);
            });
        }
        let settler = crate::world::spawn_unit(r, &mut w, actor, ids.settler, plot, None);
        let mut sim =
            Simulator::from_parts(Arc::clone(r), ids, state).with_runtime_verification(true);
        let result = sim
            .execute(
                actor,
                Command::Unit(UnitOrder::FoundCity {
                    settler,
                    name: String::new(),
                }),
            )
            .unwrap_or_else(|error| panic!("after {count} accepted, T{turn} {plot:?}: {error:?}"));
        state = sim.state;
        let (id, city) = state.city_at_plot(plot).unwrap();
        assert!(result.events.iter().any(|e| matches!(
            e,
            GameEvent::CityFounded { city, owner, plot: q }
                if *city == id && *owner == actor && *q == plot
        )));
        assert_eq!(city.owner, actor);
        assert!(state.units().get(settler).is_none());
        count += 1;
        let sample = &c["population"][(turn + 1).to_string()];
        if !sample.is_null() {
            compared += 1;
            if num(sample) != u32::from(city.population) {
                differences.push((turn, num(&c["plot"]), city.population, num(sample)));
            }
        }
        eprintln!(
            "T{turn} {plot:?} founded, population {} next sample {sample}",
            city.population
        );
    }
    eprintln!(
        "{count} supplied settlers through T{last}, {inserted} acquired centers inserted, {compared} population comparisons, differences {differences:?}, exploration control {exploration}"
    );
    differences
}

#[test]
#[ignore = "requires C6_GOTM_JSON from scripts/gotm/extract.py"]
fn gotm_ordered_foundings() {
    for path in std::env::split_paths(&std::env::var_os("C6_GOTM_JSON").unwrap()) {
        let pair: Value = serde_json::from_reader(std::fs::File::open(&path).unwrap()).unwrap();
        eprintln!("{}", path.display());
        let leader = match pair["seat"]["leader"].as_str().unwrap() {
            "LEADER_T_ROOSEVELT" => Leader::BullMoose,
            "LEADER_AMBIORIX" => Leader::Ambiorix,
            "LEADER_MANSA_MUSA" => Leader::MansaMusa,
            "LEADER_SHAKA" => Leader::Shaka,
            "LEADER_GITARJA" => Leader::Gitarja,
            other => panic!("unsupported seat {other}"),
        };
        let mut state = opening(&pair, leader);
        if leader == Leader::BullMoose
            && pair["end"]["turn"] == 203
            && pair["cities"][0]["plot"] == 2912
        {
            // GOTM 228. Group the four distinct continent hashes at the
            // fifteen saved centers (v6 Plot::Instance, byte 22).
            let mut log = DeltaLog::new();
            let mut w = state.world_mut(&mut log);
            for (continent, plots) in [
                (1, &[2912, 2741, 2905, 3329][..]),
                (2, &[2916, 2578][..]),
                (3, &[3662, 3657, 3151, 3750, 4169, 3991][..]),
                (4, &[3586, 4090, 4009][..]),
            ] {
                for &plot in plots {
                    w.set_continent(PlotId::new(plot), continent);
                }
            }
            assert_eq!(pair["cities"].as_array().unwrap().len(), 15);
            assert_eq!(
                replay(&pair, state.clone(), false),
                [
                    (139, 4169, 1, 4),
                    (148, 4090, 1, 4),
                    (153, 4009, 1, 4),
                    (158, 3991, 1, 4)
                ]
            );
            assert!(replay(&pair, state, true).is_empty());
        } else {
            assert!(replay(&pair, state, false).is_empty());
        }
    }
}

mod mali;
mod parks_228;
