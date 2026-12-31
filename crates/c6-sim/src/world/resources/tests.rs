use super::*;
use c6_core::ResourceKind;

fn fixture() -> GameState {
    let mut state = GameState::new(
        Board::new(32, 20, true, Terrain::Coast),
        crate::GameSettings {
            map_seed: 17,
            turn_limit: 100,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for i in 0..640 {
        let p = PlotId::from_index(i);
        let y = i / 32;
        if (4..16).contains(&y) {
            w.set_continent(p, if i % 32 < 16 { 1 } else { 2 });
            w.set_terrain(
                p,
                [
                    Terrain::Grassland,
                    Terrain::Plains,
                    Terrain::Desert,
                    Terrain::Tundra,
                    Terrain::Snow,
                ][i % 5],
                i % 2 == 0,
            );
            if i % 7 == 0 {
                w.set_feature(p, Feature::Woods);
            } else if i % 9 == 0 {
                w.set_feature(p, Feature::Rainforest);
            } else if i % 11 == 0 {
                w.set_feature(p, Feature::Marsh);
            }
        } else if i % 23 == 0 {
            w.set_feature(p, Feature::Ice);
        } else if i % 3 == 0 {
            w.set_feature(p, Feature::Reef);
        }
    }
    state
}

#[test]
fn abundance_matches_stock_lua_on_a_two_continent_fixture() {
    // Captured by executing the XP2 placement script with the same synthetic
    // geography, stock resource rows and the pinned Linux HavokScript
    // ordering for tied scores. No gameplay or policy draws.
    use ResourceAbundance::*;
    let r = c6_rules::stock_rules();
    for (mode, abundance, expected) in [
        (
            StartPosition::Balanced,
            Standard,
            (1699452677, 2316, 881925, [87, 34, 18]),
        ),
        (
            StartPosition::Standard,
            Sparse,
            (3909635712, 2327, 759082, [82, 30, 15]),
        ),
        (
            StartPosition::Standard,
            Standard,
            (230564389, 2284, 884337, [85, 34, 18]),
        ),
        (
            StartPosition::Standard,
            Abundant,
            (2749491723, 2190, 1064652, [97, 44, 26]),
        ),
        (
            StartPosition::Standard,
            Random,
            (2714929270, 2305, 592383, [92, 16, 18]),
        ),
    ] {
        let mut state = fixture();
        let before = state.clone();
        place(
            &mut state.world_mut(&mut crate::SimRuntime::setup()),
            Some((MapSize::Huge, MapScript::Continents)),
            abundance,
            mode,
        );
        let mut counts = [0; 3];
        let mut checksum = 0;
        for i in 0..state.board().plot_count() {
            let p = PlotId::from_index(i);
            if let Some(kind) = state.board().resource(p) {
                let row = r.distribution.iter().position(|d| d.kind == kind).unwrap();
                assert!(can_place_resource(&before, p, r.distribution[row]));
                checksum += (i + 1) * (row + 1);
                counts[r.resource(kind).class as usize] += 1;
            }
        }
        let rng = state.rng();
        assert_eq!(rng.gameplay, before.rng().gameplay);
        assert_eq!(rng.policy, before.rng().policy);
        assert_eq!(
            (rng.map.seed(), rng.map.call_count(), checksum, counts),
            expected,
            "{abundance:?}"
        );
    }
}

#[test]
fn duplicate_removal_is_immediate_wraps_and_only_targets_bonuses() {
    let mut state = GameState::new(
        Board::new(8, 6, true, Terrain::Grassland),
        crate::GameSettings {
            map_seed: 17,
            turn_limit: 100,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let columns = Candidates::new(w.state()).columns;
    // A four-plot run across the seam. Clearing x=0 leaves x=1 with
    // only one matching neighbor by the time the scan reaches it.
    for (y, k) in [
        (1, ResourceKind::Stone),
        (3, ResourceKind::Wine),
        (5, ResourceKind::Iron),
    ] {
        for x in [7, 0, 1, 2] {
            w.set_resource(PlotId::new(y * 8 + x), k);
        }
    }
    remove_duplicates(&mut w, &columns);
    let b = w.state().board();
    for (y, k) in [
        (1, ResourceKind::Stone),
        (3, ResourceKind::Wine),
        (5, ResourceKind::Iron),
    ] {
        for x in [7, 0, 1, 2] {
            assert_eq!(
                b.resource(PlotId::new(y * 8 + x)),
                (y != 1 || x != 0).then_some(k)
            );
        }
    }
}

#[test]
fn script_and_size_choose_the_water_luxury_budget() {
    use MapSize::*;
    for (size, pangaea, continents) in [
        (Duel, 1, 1),
        (Tiny, 1, 2),
        (Small, 1, 2),
        (Standard, 2, 2),
        (Large, 2, 3),
        (Huge, 2, 3),
    ] {
        assert_eq!(sea_luxuries(Some((size, MapScript::Pangaea))), pangaea);
        assert_eq!(sea_luxuries(Some((size, MapScript::Fractal))), pangaea);
        assert_eq!(
            sea_luxuries(Some((size, MapScript::SplinteredFractal))),
            continents
        );
        assert_eq!(
            sea_luxuries(Some((size, MapScript::SmallContinents))),
            continents
        );
        assert_eq!(
            sea_luxuries(Some((size, MapScript::IslandPlates))),
            [2, 2, 3, 3, 4, 4][size as usize]
        );
        assert_eq!(
            sea_luxuries(Some((size, MapScript::Continents))),
            continents
        );
    }
    assert_eq!(sea_luxuries(None), 1);
}

#[test]
fn start_position_changes_strategic_draws_only_if_passed_to_resource_generation() {
    use MapScript::*;
    let generate = |script, starts| {
        let mut state = fixture();
        place(
            &mut state.world_mut(&mut crate::SimRuntime::setup()),
            Some((MapSize::Standard, script)),
            ResourceAbundance::Standard,
            starts,
        );
        state
    };
    for script in [Fractal, SplinteredFractal, SmallContinents, IslandPlates] {
        let standard = generate(script, StartPosition::Standard);
        let balanced = generate(script, StartPosition::Balanced);
        assert_eq!(
            standard == balanced,
            matches!(script, Fractal | SplinteredFractal),
            "{script:?}"
        );
    }
}
