//! Shared XP2 map and stock seat configuration.
use super::plot;
use c6_core::{Direction, NaturalWonderKind, PlotId, StockRng};
use c6_rules::{CityState::*, Difficulty, Feature, GameSpeed, Leader::*, Terrain};
use c6_sim::state::{Board, GameState};
use c6_sim::{CityStateSelection, MapScript, MapSize, MatchConfig, Simulator, StockSetup};
use serde_json::Value;

pub fn load(header: &Value, frame: &Value) -> Simulator {
    let speed = match header["speed"].as_str().unwrap() {
        "online" => GameSpeed::Online,
        "standard" => GameSpeed::Standard,
        x => panic!("unsupported speed {x}"),
    };
    let mut cfg =
        MatchConfig::stock(MapSize::Small, MapScript::Pangaea).with_stock_turn_limit(speed);
    cfg.seed = header["seed"].as_u64().unwrap_or(42);
    cfg.map_seed = 42;
    let leaders = [TeddyRoosevelt, Hojo, Trajan, QinShiHuang, Pedro, Tomyris];
    let seats = [
        Kabul,
        Brussels,
        Mogadishu,
        Preslav,
        Nazca,
        Fez,
        Kandy,
        BandarBrunei,
        RapaNui,
    ]
    .map(Some);
    let setup = StockSetup {
        leaders: &leaders,
        speed,
        difficulty: Difficulty::Prince,
        minors: CityStateSelection {
            seats: &seats,
            ..Default::default()
        },
        ..Default::default()
    };
    // These games load XP2 alone. Later packs change village weights
    // and add disasters such as meteor showers.
    cfg.content = Default::default();
    let r = cfg.content.compiled();
    let mut state = GameState::new_at_speed(
        cfg.seed,
        cfg.map_seed,
        cfg.turn_limit,
        Board::new(74, 46, true, Terrain::Ocean),
        r.wonders.len(),
        speed,
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for i in 0..17 {
        w.set_external_controller(c6_core::PlayerId::new(i), true);
    }
    let plots = frame["plots"].as_array().unwrap();
    assert_eq!(plots.len(), 3404);
    let mut regions = vec![];
    for (i, row) in plots.iter().enumerate() {
        let p = PlotId::new(i as u32);
        let (t, f, c, res, rivers, cliffs, village, region): (
            String,
            String,
            u8,
            String,
            u8,
            u8,
            bool,
            u16,
        ) = serde_json::from_value(row.clone()).unwrap();
        regions.push(region);
        w.set_continent(p, c);
        landscape(&mut w, p, &t, &f).unwrap();
        if !res.is_empty() {
            let kind = r
                .resources
                .iter()
                .find(|k| k.key == res)
                .unwrap_or_else(|| panic!("unknown resource {res}"))
                .kind;
            w.set_resource(p, kind);
        }
        for dir in Direction::ALL {
            if rivers & dir.bit() != 0 {
                w.set_river(p, dir);
            }
            if cliffs & dir.bit() != 0 {
                w.set_cliff(p, dir);
            }
        }
        if village {
            w.place_village(p);
        }
    }
    // Plot iteration differs from the order of XP2's activity and
    // eruption rolls. Restore the feature manager's opening registry.
    let volcanoes: Vec<(u32, bool, i32)> = serde_json::from_value(frame["volcanoes"].clone())
        .expect("regenerate opening with game.py");
    let registry: Vec<_> = volcanoes
        .into_iter()
        .map(|(p, named, turn)| (PlotId::new(p), named, turn))
        .collect();
    w.restore_xp2_volcanoes(&registry).unwrap();
    w.set_camp_regions(regions);
    let mut labels = vec![0; plots.len()];
    let mut kinds = vec![];
    let mut names = vec![];
    for t in frame["territories"].as_array().unwrap() {
        let (kind, plots, name): (c6_rules::TerritoryClass, Vec<usize>, Option<(u16, u32)>) =
            serde_json::from_value(t.clone()).unwrap();
        kinds.push(kind);
        if let Some((id, owner)) = name {
            names.push((PlotId::new(plots[0] as u32), super::seat(owner), id));
        }
        for p in plots {
            labels[p] = kinds.len() as u16;
        }
    }
    w.set_territories(labels, kinds);
    for (p, owner, id) in names {
        w.name_territory(p, owner, id);
    }
    // XP2 stores the floodplains separately from all the river banks.
    // The simulator filters its banks in order when rolling for damage
    // and fertility. Register the floodplains first, in their own order.
    // The other banks are used only to discover and name the river.
    for (i, row) in frame["rivers"].as_array().unwrap().iter().enumerate() {
        let (named, banks, floodplain, edges): (bool, Vec<u32>, Vec<u32>, Vec<(u32, u32)>) =
            serde_json::from_value(row.clone()).unwrap();
        for &plot in floodplain.iter().chain(&banks) {
            w.add_river_bank(PlotId::new(plot), i as u32);
        }
        for (a, b) in edges {
            for (p, q) in [(a, b), (b, a)] {
                if floodplain.contains(&p) {
                    let p = PlotId::new(p);
                    let dir = w
                        .state()
                        .board()
                        .geometry()
                        .direction_between(p, PlotId::new(q))
                        .unwrap();
                    assert!(w.state().board().has_river_edge(p, dir));
                    w.add_floodplain_edge(p, i as u32, dir.bit());
                }
            }
        }
        w.edit_climate(|climate| climate.disasters.rivers[i].named = named);
    }
    let mut rng = StockRng::from_seed(cfg.seed);
    for _ in 0..frame["random"][1].as_u64().unwrap() {
        rng.advance();
    }
    assert_eq!(rng.seed(), frame["random"][0].as_u64().unwrap() as u32);
    let starts: Vec<_> = (0..15)
        .map(|seat| {
            plot(
                frame["units"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|u| u["owner"] == seat && u["unit_key"] == "UNIT_SETTLER")
                    .unwrap(),
            )
        })
        .collect();
    Simulator::from_map(state, cfg, setup, &starts, rng).unwrap()
}

pub fn validate(header: &Value, frame: &Value) -> Result<(), String> {
    let expected = [
        "AMERICA",
        "JAPAN",
        "ROME",
        "CHINA",
        "BRAZIL",
        "SCYTHIA",
        "KABUL",
        "BRUSSELS",
        "LISBON",
        "PRESLAV",
        "NAZCA",
        "FEZ",
        "KANDY",
        "JAKARTA",
        "RAPA_NUI",
        "FREE_CITIES",
        "BARBARIAN",
    ];
    let seats = header["seats"].as_array().ok_or("missing participants")?;
    if header["schema"] != "windows-xp2-six-v1"
        || seats.len() != expected.len()
        || seats.iter().zip(expected).enumerate().any(|(i, (p, key))| {
            p["civ"] != key
                || p["human"] != false
                || p["major"] != (i < 6)
                || p["owner"] != p["team"]
                || p["owner"] != if i < 15 { i } else { i + 47 }
        })
        || frame["kind"] != "frame"
        || frame["turn"] != 1
        || frame["step"] != 0
    {
        return Err("unsupported opening or player configuration".into());
    }
    Ok(())
}

pub fn landscape(w: &mut c6_sim::WorldMut<'_>, p: PlotId, t: &str, f: &str) -> Result<(), String> {
    let terrain = match t.trim_end_matches("_HILLS") {
        "GRASS" => Terrain::Grassland,
        "DESERT" => Terrain::Desert,
        "TUNDRA" => Terrain::Tundra,
        "PLAINS" => Terrain::Plains,
        "SNOW" => Terrain::Snow,
        "COAST" => Terrain::Coast,
        "OCEAN" => Terrain::Ocean,
        mountain if mountain.ends_with("_MOUNTAIN") => Terrain::Mountain,
        x => return Err(format!("unknown terrain {x}")),
    };
    w.set_terrain(p, terrain, t.ends_with("_HILLS"));

    let feature = match f {
        "" => Feature::None,
        "VOLCANIC_SOIL" => Feature::VolcanicSoil,
        "FOREST" => Feature::Woods,
        "JUNGLE" => Feature::Rainforest,
        "MARSH" => Feature::Marsh,
        "LAKE" => Feature::Lake,
        "ICE" => Feature::Ice,
        "REEF" => Feature::Reef,
        "OASIS" => Feature::Oasis,
        "VOLCANO" => Feature::Volcano,
        "GEOTHERMAL_FISSURE" => Feature::GeothermalFissure,
        x if x.starts_with("FLOODPLAINS") => Feature::Floodplains,
        x => {
            let order = match x {
                "TORRES_DEL_PAINE" => 9,
                "YOSEMITE" => 11,
                "IKKIL" => 27,
                "VESUVIUS" => 29,
                _ => return Err(format!("unknown landmark {x}")),
            };
            let idx = c6_rules::natural::SITES
                .iter()
                .position(|(_, d)| d.order == order)
                .unwrap();
            w.set_natural_wonder(p, NaturalWonderKind::new(idx as u16));
            if x == "VESUVIUS" {
                Feature::Volcano
            } else {
                Feature::None
            }
        }
    };
    w.set_feature(p, feature);
    Ok(())
}
