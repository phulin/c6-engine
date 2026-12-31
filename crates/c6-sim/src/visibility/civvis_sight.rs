//! Replay only the first full poll, before city founding, movement or contact.
use super::unit_sight;
use crate::state::{Board, GameState, reports::SightTerrain};
use c6_core::UnitKind;
use c6_core::{BitSet, EntityId, PlotId};
use c6_rules::{Feature, Terrain, stock_rules};
use serde::Deserialize;

#[derive(Deserialize)]
struct Plot {
    x: u16,
    y: u16,
    terrain: Terrain,
    hills: bool,
    feature: Feature,
}

#[derive(Deserialize)]
struct Frame {
    run: String,
    width: u16,
    height: u16,
    units: [[u16; 2]; 2],
    plots: Vec<Plot>,
}

fn replay(frame: Frame) {
    let r = stock_rules();
    let board = Board::new(frame.width, frame.height, true, Terrain::Grassland);
    let count = board.geometry().plot_count();
    let mut expected = BitSet::new(count);
    let mut state = GameState::new(
        board,
        crate::GameSettings {
            seed: 0,
            map_seed: 0,
            turn_limit: 1,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut world = state.world_mut(&mut context);
    for tile in frame.plots {
        let p = world
            .state()
            .board()
            .geometry()
            .plot_at(tile.x, tile.y)
            .unwrap();
        assert!(expected.insert(p.index()), "duplicate tile");
        world.set_terrain(p, tile.terrain, tile.hills);
        world.set_feature(p, tile.feature);
    }
    let board = state.board();
    let g = board.geometry();
    let [settler, warrior] = frame.units.map(|[x, y]| g.plot_at(x, y).unwrap());
    assert_eq!(g.distance(settler, warrior), 1);
    assert_eq!(
        (
            r.unit(UnitKind::Settler).sight,
            r.unit(UnitKind::Warrior).sight
        ),
        (3, 2)
    );

    // All first-ring inputs for the Settler are known. At most one missing
    // second-ring tile can enter any outer ray (including the Warrior's).
    let mut missing = None;
    let mut unseen_outer = 0;
    for i in 0..count {
        let p = PlotId::from_index(i);
        if !expected.contains(i) {
            match g.distance(settler, p) {
                0 | 1 => panic!("{}: missing adjacent {:?}", frame.run, g.coord(p)),
                2 => assert!(missing.replace(p).is_none(), "unsupported opening"),
                3 => unseen_outer += 1,
                _ => {}
            }
        }
    }

    // Outer targets never block other rays. Level zero is their least
    // visible case. If even that is visible, the recording contradicts
    // the simulator. Never assume the actual terrain of a hidden target.
    let mut matches = 0;
    let mut differences = Vec::new();
    for (terrain, hills, feature) in [
        (Terrain::Grassland, false, Feature::None),
        (Terrain::Grassland, true, Feature::None),
        (Terrain::Grassland, true, Feature::Woods),
        (Terrain::Mountain, false, Feature::None),
    ] {
        let mut seen = BitSet::new(count);
        for (origin, kind) in [(settler, UnitKind::Settler), (warrior, UnitKind::Warrior)] {
            let def = r.unit(kind);
            unit_sight(
                board,
                origin,
                def.sight.into(),
                super::rays::elevation(board.terrain(origin), board.is_hills(origin)),
                false,
                def,
                |p| {
                    if Some(p) == missing {
                        SightTerrain {
                            terrain,
                            hills,
                            feature,
                        }
                    } else {
                        SightTerrain::read(board, p)
                    }
                },
                |i, _| {
                    seen.insert(i);
                },
            );
        }
        if expected == seen {
            matches += 1;
        } else {
            differences.push(
                (0..count)
                    .filter(|&i| seen.contains(i) != expected.contains(i))
                    .map(|i| (g.coord(PlotId::from_index(i)), seen.contains(i)))
                    .collect::<Vec<_>>(),
            );
        }
        if missing.is_none() {
            break;
        }
    }
    assert!(
        matches > 0,
        "{} differing (plot, simulated visibility) by level: {differences:?}",
        frame.run
    );
    println!(
        "{} 1/0 visible={} missing_inner={} unseen_outer={unseen_outer} compatible_cases={matches}",
        frame.run,
        expected.count_ones(),
        missing.is_some() as u8
    );
}

#[test]
#[ignore = "run python3 scripts/native/civvis_sight.py beside CIVVIS"]
fn recorded() {
    let frames: Vec<Frame> = serde_json::from_str(&std::env::var("CIVVIS_SIGHT").unwrap()).unwrap();
    assert_eq!(frames.len(), 3);
    for frame in frames {
        replay(frame);
    }
}
