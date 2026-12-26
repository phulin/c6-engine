use super::*;
use c6_core::{Direction, StockRng};
use c6_rules::stock_rules;
use c6_state::{DeltaLog, GameState};

fn field() -> GameState {
    let mut s = GameState::new(3, 17, 100, Board::new(24, 16, true, Terrain::Grassland), 0);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for i in 0..384 {
        w.set_continent(PlotId::from_index(i), 1);
    }
    s
}
fn at(x: usize, y: usize) -> PlotId {
    PlotId::from_index(y * 24 + x)
}

#[test]
fn strategic_reveal_fresh_water_and_ice_feed_native_fertility() {
    let (r, ids) = stock_rules();
    let mut s = field();
    let p = at(3, 8);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    assert_eq!(fertility::base(r, w.state(), p), 4);
    w.set_resource(p, ids.horses);
    assert_eq!(fertility::base(r, w.state(), p), 13);
    w.set_river(p, Direction::East);
    w.recompute_fresh_water();
    w.set_terrain(at(2, 8), Terrain::Mountain, false);
    assert_eq!(fertility::base(r, w.state(), p), 17);
    w.set_terrain(at(4, 8), Terrain::Coast, false);
    w.set_feature(at(4, 8), Feature::Ice);
    assert_eq!(fertility::base(r, w.state(), p), 0);
}

#[test]
fn divisions_round_up_chop_whole_columns_and_reuse_major_regions() {
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let values = vec![4; 384];
    let mut regions = Regions::new(w.state().board(), &values, 300, 5);
    assert_eq!(regions.major.len(), 6);
    assert!(regions.major.iter().all(|r| r.score == 256));
    assert_eq!(
        regions
            .major
            .iter()
            .map(|r| (r.west, r.south))
            .collect::<Vec<_>>(),
        [(0, 0), (0, 8), (8, 0), (8, 8), (16, 0), (16, 8)]
    );
    regions.minors(w.state(), &values, &[at(3, 5)], 0);
    assert_eq!(regions.minor.len(), 6);
    assert!(regions.minor.last().unwrap().score < 256);
    // Crossing a continent boundary on continuous land starts another
    // area. Neither the cutoff nor the landmass flood fill skips peaks.
    for i in 0..75 {
        let p = PlotId::from_index(i);
        w.set_terrain(p, Terrain::Mountain, false);
        w.set_continent(p, 2);
    }
    assert_eq!(
        Regions::new(w.state().board(), &values, 300, 1).major.len(),
        2
    );
    w.set_continent(PlotId::from_index(74), 1);
    let regions = Regions::new(w.state().board(), &values, 300, 1);
    assert_eq!((regions.major.len(), regions.minor.len()), (1, 1));
    assert_eq!(regions.minor[0].score, 296);
}

#[test]
fn east_west_chopped_edges_compare_y_and_minor_exclusion_halves_at_each_start() {
    let s = field();
    let region = Region {
        west: 4,
        east: 20,
        north: 14,
        south: 0,
        chopped: [true, false, false, false],
        ..Default::default()
    };
    assert_eq!(
        fertility::weighted(&s, 100, at(12, 7), Some(&region), &[], true),
        0
    );
    assert_eq!(
        fertility::weighted(&s, 100, at(12, 8), Some(&region), &[], true),
        99
    );
    let starts = [at(2, 8), at(12, 8), at(20, 8)];
    for (x, value) in [
        (4, 0),
        (5, 25),
        (6, 50),
        (7, 75),
        (8, 100),
        (12, 0),
        (13, 25),
        (20, 25),
        (21, 50),
    ] {
        assert_eq!(
            fertility::weighted(&s, 100, at(x, 8), None, &starts, true),
            value,
            "x={x}"
        );
    }
}

#[test]
fn valid_start_consumes_food_direction_then_production_shuffle_but_fallback_keeps_resource() {
    let (r, ids) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let center = at(10, 8);
    w.set_resource(center, ids.stone);
    let region = Region {
        west: 10,
        east: 10,
        south: 8,
        north: 8,
        ..Default::default()
    };
    let decide = |w: &mut WorldMut<'_>| {
        placement::choose(r, w, &region, &[0; 384], &[4; 384], &[], None, false).unwrap()
    };
    assert!(!decide(&mut w).accepted);
    assert_eq!(w.state().board().resource(center), Some(ids.stone));
    w.set_river(center, Direction::East);
    w.recompute_fresh_water();
    assert!(decide(&mut w).accepted);
    assert_eq!(w.state().board().resource(center), None);
    placement::boost(r, ids, &mut w, center);
    let mut rng = StockRng::from_seed(17);
    rng.below(6);
    let dir = rng.draw_index(6);
    let q = w.state().board().geometry().neighbors_raw(center)[dir];
    assert_eq!(w.state().board().resource(q), Some(ids.stone));
    assert_eq!(w.state().rng().map.call_count(), 5);
}

#[test]
fn bias_lottery_counts_each_australian_row_and_uses_axial_corners_through_the_seam() {
    let (r, ids) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let p = at(0, 8);
    let q = at(21, 6);
    let far = at(12, 8);
    w.set_resource(q, ids.horses);
    let b = w.state().board();
    assert_eq!(b.geometry().distance(p, q), 4);
    assert!(around(b, p, 2, 2).any(|a| a == q));
    let aus = r.leader(Some(Leader::JohnCurtin)).unwrap().start.clone();
    let mut rng = StockRng::from_seed(5);
    // With two seats, tier two reserves the first plot despite a lack
    // of coast. The other player then holds the sole remaining plot.
    let seats = [Start::default(), aus.clone()];
    assert_eq!(
        bias::assign(
            b,
            &[Terrain::Grassland; 384],
            &[far, p],
            &seats,
            false,
            &mut rng
        ),
        [p, far]
    );
    // Three seats trigger recursive removal. Reserving the horses
    // leaves the first player only the third plot. Reserving that plot
    // forces the last player onto the horses before the outer loop can
    // reach them. Australia gets the spare plot in the final pass.
    let third = at(6, 8);
    let seats = [Start::default(), aus, Start::default()];
    let mut rng = StockRng::from_seed(5);
    assert_eq!(
        bias::assign(
            b,
            &[Terrain::Grassland; 384],
            &[far, p, third],
            &seats,
            false,
            &mut rng
        ),
        [third, far, p]
    );
    assert_eq!(rng.call_count(), 4);
    // An earlier resource search sees the same axial corner directly.
    let seats = [
        r.leader(Some(Leader::Tomyris)).unwrap().start.clone(),
        Start::default(),
    ];
    assert_eq!(
        bias::assign(
            b,
            &[Terrain::Grassland; 384],
            &[far, p],
            &seats,
            false,
            &mut rng
        ),
        [p, far]
    );
}

#[test]
fn villages_respect_column_order_terrain_and_player_distance() {
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let start = at(0, 0);
    villages(&mut w, &[start]);
    let b = w.state().board();
    let plots: Vec<_> = (0..384)
        .map(PlotId::from_index)
        .filter(|&p| b.has_village(p))
        .collect();
    assert_eq!(plots.len(), 3);
    assert!(plots.iter().all(|&p| b.geometry().distance(p, start) > 3));
    assert!(plots.iter().any(|&p| b.geometry().coord(p).x == 0));
}

#[test]
fn native_sort_partitions_large_equal_groups_only_and_ocean_lottery_uses_nearest_start() {
    let mut small = std::array::from_fn::<_, 28, _>(|i| i);
    region::order(&mut small, |_| 1);
    assert_eq!(small[0], 0);
    let mut large = std::array::from_fn::<_, 29, _>(|i| i);
    region::order(&mut large, |_| 1);
    assert_eq!(large[0], 28);
    let b = Board::new(24, 16, true, Terrain::Ocean);
    let mut starts = [at(1, 6), PlotId::NONE];
    set_ocean(&b, &[at(2, 6), at(23, 6), at(13, 6)], &[1], &mut starts);
    assert_eq!(starts[1], at(13, 6));
}
