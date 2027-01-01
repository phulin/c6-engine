//! Build the simulator from native XP2 starting plots and player slots.
use super::plot;
use c6_core::{Direction, NaturalWonderKind, PlotId, StockRng};
use c6_rules::{CityState, Difficulty, Feature, GameSpeed, Leader, Terrain};
use c6_sim::state::{Board, GameState};
use c6_sim::{CityStateSelection, GameSettings, MapSize, Roster, Simulator};
use serde_json::Value;

fn major(seat: &Value, installed: bool) -> Result<Leader, String> {
    use Leader::*;
    let civ = seat["civ"].as_str().ok_or("missing civilization")?;
    let leader = seat["leader"].as_str().ok_or("missing leader")?;
    Ok(match (civ, leader) {
        ("AMERICA", "T_ROOSEVELT") if installed => BullMoose,
        ("AMERICA", "T_ROOSEVELT") => TeddyRoosevelt,
        ("AMERICA", "T_ROOSEVELT_ROUGHRIDER") => RoughRider,
        ("ARABIA", "SALADIN") => Saladin,
        ("AUSTRALIA", "JOHN_CURTIN") => JohnCurtin,
        ("AZTEC", "MONTEZUMA") => Montezuma,
        ("BABYLON_STK", "HAMMURABI") => Hammurabi,
        ("BRAZIL", "PEDRO") => Pedro,
        ("BYZANTIUM", "BASIL") => BasilII,
        ("CANADA", "LAURIER") => Laurier,
        ("CHINA", "KUBLAI_KHAN_CHINA") => KublaiChina,
        ("CHINA", "QIN") => QinShiHuang,
        ("CREE", "POUNDMAKER") => Poundmaker,
        ("EGYPT", "CLEOPATRA") => Cleopatra,
        ("EGYPT", "RAMSES") => Ramses,
        ("ENGLAND", "ELEANOR_ENGLAND") => EleanorEngland,
        ("ENGLAND", "VICTORIA") => Victoria,
        ("ETHIOPIA", "MENELIK") => MenelikII,
        ("FRANCE", "CATHERINE_DE_MEDICI") => Catherine,
        ("FRANCE", "CATHERINE_DE_MEDICI_ALT") => Magnificence,
        ("FRANCE", "ELEANOR_FRANCE") => EleanorFrance,
        ("GAUL", "AMBIORIX") => Ambiorix,
        ("GEORGIA", "TAMAR") => Tamar,
        ("GERMANY", "BARBAROSSA") => Frederick,
        ("GRAN_COLOMBIA", "SIMON_BOLIVAR") => SimonBolivar,
        ("GREECE", "GORGO") => Gorgo,
        ("GREECE", "PERICLES") => Pericles,
        ("HUNGARY", "MATTHIAS_CORVINUS") => Matthias,
        ("INCA", "PACHACUTI") => Pachacuti,
        ("INDIA", "GANDHI") => Gandhi,
        ("INDONESIA", "GITARJA") => Gitarja,
        ("JAPAN", "HOJO") => Hojo,
        ("KHMER", "JAYAVARMAN") => Jayavarman,
        ("KONGO", "MVEMBA") => Mvemba,
        ("KOREA", "SEJONG") => Sejong,
        ("MACEDON", "ALEXANDER") => Alexander,
        ("MALI", "MANSA_MUSA") => MansaMusa,
        ("MAORI", "KUPE") => Kupe,
        ("MAPUCHE", "LAUTARO") => Lautaro,
        ("MAYA", "LADY_SIX_SKY") => LadySixSky,
        ("MONGOLIA", "GENGHIS_KHAN") => GenghisKhan,
        ("NETHERLANDS", "WILHELMINA") => Wilhelmina,
        ("NORWAY", "HARALD_ALT") => HaraldVarangian,
        ("NORWAY", "HARDRADA") => Harald,
        ("NUBIA", "AMANITORE") => Amanitore,
        ("OTTOMAN", "SULEIMAN") => Suleiman,
        ("PERSIA", "CYRUS") => Cyrus,
        ("PHOENICIA", "DIDO") => Dido,
        ("POLAND", "JADWIGA") => Jadwiga,
        ("PORTUGAL", "JOAO_III") => Joao,
        ("ROME", "TRAJAN") => Trajan,
        ("RUSSIA", "PETER_GREAT") => Peter,
        ("SCOTLAND", "ROBERT_THE_BRUCE") => RobertTheBruce,
        ("SCYTHIA", "TOMYRIS") => Tomyris,
        ("SPAIN", "PHILIP_II") => Philip,
        ("SUMERIA", "GILGAMESH") => Gilgamesh,
        ("SWEDEN", "KRISTINA") => Kristina,
        ("VIETNAM", "LADY_TRIEU") => LadyTrieu,
        ("ZULU", "SHAKA") => Shaka,
        _ => return Err(format!("unsupported XP2 leader {civ}/{leader}")),
    })
}

fn minor(seat: &Value) -> Result<Option<CityState>, String> {
    let civ = seat["civ"].as_str().ok_or("missing city-state")?;
    let name = match civ {
        "JAKARTA" => "BANDAR_BRUNEI",
        "PALENQUE" => "Mitla",
        "LISBON" => "Mogadishu",
        "ANTIOCH" => "Venice",
        "BABYLON" => "Anshan",
        key => key,
    };
    CityState::ALL
        .into_iter()
        .find(|s| s.name().replace([' ', '-'], "_").eq_ignore_ascii_case(name))
        .map(Some)
        .ok_or_else(|| format!("unsupported XP2 city-state {civ}"))
}

pub fn load(header: &Value, frame: &Value) -> Result<Simulator, String> {
    let installed = header["installed"] == true;
    let slots = header["seats"].as_array().ok_or("missing participants")?;
    if header["schema"] != "windows-xp2-six-v1"
        || slots.len() != 17
        || slots[15]["civ"] != "FREE_CITIES"
        || slots[16]["civ"] != "BARBARIAN"
        || slots.iter().enumerate().any(|(i, p)| {
            p["human"] != false
                || p["major"] != (i < 6)
                || p["team"] != if installed || i < 15 { i } else { i + 47 }
                || p["owner"] != if i < 15 { i } else { i + 47 }
        })
        || frame["kind"] != "frame"
        || frame["turn"] != 1
        || frame["step"] != 0
    {
        return Err("unsupported opening or player configuration".into());
    }
    let speed = match header["speed"].as_str() {
        Some("online") => GameSpeed::Online,
        Some("standard") => GameSpeed::Standard,
        x => return Err(format!("unsupported speed {x:?}")),
    };
    let leaders = slots[..6]
        .iter()
        .map(|seat| major(seat, installed))
        .collect::<Result<Vec<_>, _>>()?;
    let seats = slots[6..15]
        .iter()
        .map(minor)
        .collect::<Result<Vec<_>, _>>()?;
    let roster = Roster {
        major_players: 6,
        city_states: 9,
        leaders: &leaders,
        difficulty: Difficulty::Prince,
        minors: CityStateSelection {
            seats: &seats,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut state = GameState::new(
        Board::new(74, 46, true, Terrain::Ocean),
        GameSettings {
            seed: header["seed"].as_u64().ok_or("missing game seed")?,
            map_seed: header["map_seed"].as_u64().ok_or("missing map seed")?,
            turn_limit: speed.turn_limit(),
            content: if installed {
                c6_rules::Content::INSTALLED
            } else {
                c6_rules::Content::NO_EXTRA_PACKS
            },
            speed,
            ..Default::default()
        },
    );
    let r = state.rules();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let tree = research_tree(w.state(), frame)?;
    w.set_climate_map_size(Some(MapSize::Small));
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
        landscape(&mut w, p, &t, &f)?;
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
    use c6_sim::state::climate::Lowland;
    let registry = |field: &str| {
        serde_json::from_value::<Vec<(u32, u8)>>(frame[field].clone())
            .map_err(|e| format!("missing or invalid {field} in opening: {e}"))
    };
    for (plot, phase) in registry("melting_ice")? {
        w.add_melting_ice(PlotId::new(plot), phase);
    }
    for (plot, level) in registry("lowlands")? {
        let height = match level {
            1 => Lowland::OneMeter,
            2 => Lowland::TwoMeters,
            3 => Lowland::ThreeMeters,
            _ => return Err(format!("invalid lowland height {level}")),
        };
        w.set_lowland(PlotId::new(plot), height);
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
        w.set_river_named(i as u32, named);
    }
    let mut rng = StockRng::from_seed(w.state().seed());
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
    // Map setup consumes the original tree draws before rolling player
    // agendas. Restore the saved graph without shifting those rolls.
    let mut sim = Simulator::from_map(state, roster, &starts, rng)
        .map_err(|e| format!("invalid native opening {e:?}"))?;
    sim.world_mut().set_research(tree);
    Ok(sim)
}

/// These rolls precede the recorded gameplay RNG. All seats use the same
/// Future Era costs and prerequisite graph from the opening save.
fn research_tree(
    s: &GameState,
    frame: &Value,
) -> Result<c6_sim::state::research::Research, String> {
    use c6_sim::state::research::{Node, Research};
    fn nodes(
        rows: &Value,
        index: impl Fn(&str) -> Option<(usize, c6_rules::Era)>,
    ) -> Result<Vec<Node>, String> {
        let rows: Vec<(String, i32, Vec<String>)> =
            serde_json::from_value(rows.clone()).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for (name, cost, requirements) in rows {
            let Some((id, c6_rules::Era::Future)) = index(&name) else {
                continue;
            };
            let mut prereqs = c6_core::BitMask128::EMPTY;
            let mut rolled = [u8::MAX; 7];
            for (slot, key) in requirements.iter().enumerate() {
                let (p, _) = index(key).ok_or_else(|| format!("unknown prerequisite {key}"))?;
                *rolled.get_mut(slot).ok_or("too many prerequisites")? = p as u8;
                prereqs.insert(p);
            }
            out.push(Node {
                index: id as u16,
                cost,
                prereqs,
                rolled,
            });
        }
        out.sort_by_key(|n| n.cost);
        Ok(out)
    }
    let tree = &frame["research"];
    let r = s.rules();
    let techs = nodes(&tree["techs"], |name| {
        super::orders::tech(s, name).map(|k| (k.index(), r.tech(k).era))
    })?;
    let civics = nodes(&tree["civics"], |name| {
        super::orders::civic(s, name).map(|k| (k.index(), r.civic(k).era))
    })?;
    if techs.len()
        != r.techs
            .iter()
            .filter(|d| d.era == c6_rules::Era::Future)
            .count()
        || civics.len()
            != r.civics
                .iter()
                .filter(|d| d.era == c6_rules::Era::Future)
                .count()
    {
        return Err("incomplete Future Era research tree".into());
    }
    Ok(Research { techs, civics })
}

// A controller can have selected research before recording begins, even
// when it has no cities. Only the opening save supplies these choices.
pub fn research(sim: &mut Simulator, start: &super::import::Frame) -> Result<(), String> {
    for raw in 0..6 {
        let player = super::seat(raw);
        let techs = start
            .tech
            .get(raw as usize)
            .and_then(|a| a.resolve_queue(|name| super::orders::tech(sim.state(), name)))
            .ok_or_else(|| format!("unknown opening tech queue for {player:?}"))?;
        let civics = start
            .civic
            .get(raw as usize)
            .and_then(|a| a.resolve_queue(|name| super::orders::civic(sim.state(), name)))
            .ok_or_else(|| format!("unknown opening civic queue for {player:?}"))?;
        let mut w = sim.world_mut();
        w.set_tech_queue(player, &techs);
        w.set_civic_queue(player, &civics);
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
            let wonder = match x {
                "BARRIER_REEF" => NaturalWonderKind::GreatBarrierReef,
                "CLIFFS_DOVER" => NaturalWonderKind::CliffsOfDover,
                "CRATER_LAKE" => NaturalWonderKind::CraterLake,
                "DEAD_SEA" => NaturalWonderKind::DeadSea,
                "EVEREST" => NaturalWonderKind::MountEverest,
                "GALAPAGOS" => NaturalWonderKind::GalapagosIslands,
                "KILIMANJARO" => NaturalWonderKind::MountKilimanjaro,
                "PANTANAL" => NaturalWonderKind::Pantanal,
                "PIOPIOTAHI" => NaturalWonderKind::Piopiotahi,
                "TORRES_DEL_PAINE" => NaturalWonderKind::TorresDelPaine,
                "TSINGY" => NaturalWonderKind::TsingyDeBemaraha,
                "YOSEMITE" => NaturalWonderKind::Yosemite,
                "HA_LONG_BAY" => NaturalWonderKind::HaLongBay,
                "EYJAFJALLAJOKULL" => NaturalWonderKind::Eyjafjallajokull,
                "LYSEFJORDEN" => NaturalWonderKind::Lysefjord,
                "GIANTS_CAUSEWAY" => NaturalWonderKind::GiantsCauseway,
                "ULURU" => NaturalWonderKind::Uluru,
                "DELICATE_ARCH" => NaturalWonderKind::DelicateArch,
                "EYE_OF_THE_SAHARA" => NaturalWonderKind::EyeOfTheSahara,
                "LAKE_RETBA" => NaturalWonderKind::LakeRetba,
                "MATTERHORN" => NaturalWonderKind::Matterhorn,
                "RORAIMA" => NaturalWonderKind::MountRoraima,
                "UBSUNUR_HOLLOW" => NaturalWonderKind::UbsunurHollow,
                "ZHANGYE_DANXIA" => NaturalWonderKind::ZhangyeDanxia,
                "CHOCOLATEHILLS" => NaturalWonderKind::ChocolateHills,
                "DEVILSTOWER" => NaturalWonderKind::MatoTipila,
                "GOBUSTAN" => NaturalWonderKind::Gobustan,
                "IKKIL" => NaturalWonderKind::IkKil,
                "PAMUKKALE" => NaturalWonderKind::Pamukkale,
                "VESUVIUS" => NaturalWonderKind::MountVesuvius,
                "WHITEDESERT" => NaturalWonderKind::WhiteDesert,
                "BERMUDA_TRIANGLE" => NaturalWonderKind::BermudaTriangle,
                "FOUNTAIN_OF_YOUTH" => NaturalWonderKind::FountainOfYouth,
                "PAITITI" => NaturalWonderKind::Paititi,
                _ => return Err(format!("unknown landmark {x}")),
            };
            w.set_natural_wonder(p, wonder);
            if matches!(x, "VESUVIUS" | "KILIMANJARO" | "EYJAFJALLAJOKULL") {
                Feature::Volcano
            } else {
                Feature::None
            }
        }
    };
    w.set_feature(p, feature);
    Ok(())
}
