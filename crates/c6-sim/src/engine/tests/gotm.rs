//! Ordered settlement observations from scripts/gotm/extract.py.
use super::*;
use crate::state::{Board, Player};
use c6_core::{Direction, NaturalWonderKind, PlotId};
use c6_core::{DistrictKind, UnitKind};
use c6_rules::{Age, Dedication, Feature, Leader, Terrain};
use serde_json::Value;

fn num(v: &Value) -> u32 {
    v.as_u64().unwrap().try_into().unwrap()
}

fn opening(pair: &Value, leader: Leader) -> GameState {
    load_map(pair, "start", leader)
}

fn load_map(pair: &Value, snapshot: &str, leader: Leader) -> GameState {
    let r = stock_rules();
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
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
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
                if r.natural_wonders[index].eruption.is_some() {
                    Feature::Volcano
                } else {
                    Feature::None
                }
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
            c6_core::GovernmentKind::Chiefdom,
        ));
    }
    w.player_mut(PlayerId::new(0))
        .unwrap()
        .set_leader(Some(leader));
    state
}

fn replay(pair: &Value, mut state: GameState, exploration: bool) -> Vec<(u32, u32, u16, u32)> {
    let r = stock_rules();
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
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_turn(turn);
        // Keep acquired sites as spacing obstacles. Reacquisitions
        // do not establish additional centers.
        if c["founded"].is_null() {
            if w.state().city_at_plot(plot).is_none() {
                crate::lifecycle::apply_found_city(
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
        let settler = crate::world::spawn_unit(&mut w, actor, UnitKind::Settler, plot, None);
        let mut sim = Simulator::from_parts(Arc::clone(r), state).with_runtime_verification(true);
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
            continents_228(&mut state);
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

mod gaul_227;
mod mali;
mod parks_228;
mod revival_218;
mod zulu_222;

#[test]
#[ignore = "requires the full GOTM 227 save pair"]
fn gotm_227_acquired_campus_and_mine_border() {
    use crate::{
        economy::construction,
        lifecycle::{apply_found_city, ownership},
    };
    use c6_core::EntityId;
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["seat"]["leader"], "LEADER_AMBIORIX");
    let cities = pair["cities"].as_array().unwrap();
    let acquired = cities.iter().find(|c| c["founded"].is_null()).unwrap();
    assert_eq!(acquired["plot"], 2675);
    let seats: Vec<_> = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["plot"] == acquired["plot"])
        .map(|c| num(&c["owner"]))
        .collect();
    assert_eq!(seats, [3, 0]);
    let plots = pair["end"]["plots"].as_array().unwrap();
    let mut state = opening(&pair, Leader::Ambiorix);
    let g = state.board().geometry();
    let mut mines = 0;
    let mut foreign_edges = 0;
    for (index, p) in plots.iter().enumerate() {
        if p["saved_owner"] != 0 || p["im"] != "IMPROVEMENT_MINE" {
            continue;
        }
        mines += 1;
        let city = cities.iter().find(|c| c["id"] == p["oc"]).unwrap();
        let center = PlotId::new(num(&city["plot"]));
        for n in g
            .neighbors_raw(PlotId::new(index as u32))
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if g.distance(center, n) <= 3 {
                let seat = num(&plots[n.index()]["saved_owner"]);
                foreign_edges += usize::from(seat != 0);
            }
        }
    }
    assert_eq!((mines, foreign_edges), (163, 21));

    // Supply the previous owner's completed Campus and a single vacant
    // tile. The two snapshots do not date the Mine or any tile acquisition.
    let r = stock_rules();
    let gaul = PlayerId::new(0);
    let other = PlayerId::new(3);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let mut found = |owner, plot| {
        apply_found_city(
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        )
    };
    found(gaul, 3427);
    let rival = found(other, 2337);
    let city = found(other, 2675);
    let campus = PlotId::new(2759);
    assert!(
        acquired["districts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["plot"] == 2759 && d["type"] == "DISTRICT_CAMPUS" && d["complete"] == true)
    );
    assert_eq!(
        pair["totals"]["DistrictsBuiltByType"]["DISTRICT_CAMPUS"],
        12
    );
    assert_eq!(
        cities
            .iter()
            .flat_map(|v| v["districts"].as_array().unwrap())
            .filter(|d| d["type"] == "DISTRICT_CAMPUS" && d["complete"] == true)
            .count(),
        13
    );
    w.set_feature(campus, Feature::None);
    construction::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Campus,
            plot: campus,
        },
    );
    ownership::transfer(&mut w, city, gaul, 100);
    let district = w.state().board().district(campus).unwrap();
    assert_eq!(
        w.state().districts().get(district).unwrap().kind,
        DistrictKind::Campus
    );
    assert_eq!(w.state().board().city_owner(campus), Some(city));
    let site = PlotId::new(2507);
    assert_eq!(plots[site.index()]["im"], "IMPROVEMENT_MINE");
    w.claim_plot_for_city(city, site);
    for foreign in [2506, 2423, 2424] {
        w.claim_plot_for_city(rival, PlotId::new(foreign));
    }
    assert_eq!(w.state().board().owner(PlotId::new(2508)), None);
    w.player_mut(gaul)
        .unwrap()
        .insert_tech(c6_core::TechKind::Mining);
    let builder = crate::world::spawn_unit(&mut w, gaul, UnitKind::Builder, site, None);
    let mut sim = Simulator::from_parts(Arc::clone(r), state).with_runtime_verification(true);
    sim.execute(
        gaul,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: c6_core::ImprovementKind::Mine,
        }),
    )
    .unwrap();
    let b = sim.state().board();
    for n in b.geometry().neighbors_raw(site) {
        let saved = &plots[n.index()];
        assert_eq!(
            b.owner(n).unwrap().index(),
            num(&saved["saved_owner"]) as usize
        );
        assert_eq!(b.city_owner(n) == Some(city), saved["oc"] == acquired["id"]);
    }
}

fn report<'a>(pair: &'a Value, c: &Value) -> &'a Value {
    pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["uid"] == c["uid"])
        .unwrap()
}

fn order(w: &mut crate::WorldMut<'_>, id: c6_core::CityId, item: ProductionItem) {
    let r = stock_rules();
    let city = w.state().cities().get(id).unwrap();
    assert!(city.queue.is_empty());
    crate::economy::can_produce(r, w.state(), id, item).unwrap();
    let cost = crate::economy::city_production_cost_hundredths(r, w.state(), city, item);
    crate::economy::queue::place_order(
        w,
        id,
        crate::state::ProductionOrder {
            item,
            cost,
            progress: 0,
            fraction: 0,
        },
        false,
    );
}

fn continents_228(state: &mut GameState) {
    // GOTM 228. Group the four distinct continent hashes at the
    // fifteen saved centers (v6 Plot::Instance, byte 22).
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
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
}

mod moves_218;
mod opening_218;
mod promotions_218;
mod traders_218;
