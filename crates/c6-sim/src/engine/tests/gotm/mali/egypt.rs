//! Seat 3. The ledger and the surviving location arrays supply different coordinates.
use super::*;
use crate::world::spawn_unit;
use c6_state::MomentKey;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_ramses_early_moments() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let owner = PlayerId::new(3);
    crate::traits::initialize(r, &mut w, owner, r.leader(Some(Leader::Ramses)).unwrap());
    let mut found = |turn, site| {
        w.set_turn(turn);
        let p = PlotId::new(site);
        let settler = spawn_unit(r, &mut w, owner, i.settler, p, None);
        crate::lifecycle::apply_found_city(r, i, &mut w, owner, settler, p, String::new())
    };
    let capital = found(1, 3830);
    let city = found(4, 3911);
    let plot = PlotId::new(3912);
    assert_eq!(pair["end"]["plots"][3912]["im"], "IMPROVEMENT_FORT");
    assert_eq!(
        pair["end"]["plots"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["saved_owner"] == 3 && v["im"] == "IMPROVEMENT_SPHINX")
            .count(),
        27
    );
    w.claim_plot_for_city(city, plot);
    w.set_turn(17);
    let kind = r
        .improvements
        .iter()
        .find(|d| d.key == "sphinx")
        .unwrap()
        .kind;
    let builder = spawn_unit(r, &mut w, owner, i.builder, plot, None);
    assert!(economy::can_build_improvement(r, w.state(), owner, builder, kind).is_err());
    w.player_mut(owner).unwrap().insert_civic(i.c_craftsmanship);
    let score = |s: &GameState| s.players().get(owner).unwrap().ages.era_score;
    let before = score(w.state());
    let site = economy::can_build_improvement(r, w.state(), owner, builder, kind).unwrap();
    economy::apply_build_improvement(r, i, &mut w, builder, site, kind);
    assert_eq!(score(w.state()), before + 4);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::UniqueImprovement(kind)))
    );
    let y = economy::plot_yields(r, w.state(), plot, Some(owner));
    assert_eq!((y.culture, y.faith), (100, 100));
    w.set_turn(30);
    let bath = r
        .wonders
        .iter()
        .find(|d| d.key == "great_bath")
        .unwrap()
        .kind;
    let plot = PlotId::new(3831);
    w.claim_plot_for_city(capital, plot);
    assert_eq!(w.state().board().feature(plot), Feature::Floodplains);
    let before = w.state().players().get(owner).unwrap().culture_overflow;
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        capital,
        ProductionItem::Wonder { kind: bath, plot },
    );
    assert_eq!(
        w.state().players().get(owner).unwrap().culture_overflow - before,
        5400
    );
    w.set_turn(36);
    let unit = r
        .units
        .iter()
        .find(|d| d.collection_index == 41)
        .unwrap()
        .kind;
    w.player_mut(owner)
        .unwrap()
        .insert_tech(r.unit(unit).prereq_tech.unwrap());
    for k in [unit, i.heavy_chariot] {
        economy::can_produce(r, w.state(), capital, ProductionItem::Unit(k)).unwrap();
    }
    let before = score(w.state());
    let id = spawn_unit(r, &mut w, owner, unit, PlotId::new(3830), None);
    crate::progression::unit_created(r, &mut w, id);
    assert_eq!(score(w.state()), before + 4);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::UniqueUnit(unit)))
    );
}

#[test]
fn gotm_226_ramses_and_sphinx_conditions() {
    let (r, i) = stock_rules();
    let (mut s, city) = synthetic_capital();
    let owner = PlayerId::new(0);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let d = r.improvements.iter().find(|d| d.key == "sphinx").unwrap();
    let plot = PlotId::new(56);
    let site = |s: &GameState| economy::improvement_site(r, s, owner, plot, d.kind);
    w.player_mut(owner).unwrap().insert_civic(i.c_craftsmanship);
    assert!(site(w.state()).is_err());
    w.player_mut(owner)
        .unwrap()
        .set_leader(Some(Leader::Ramses));
    w.set_terrain(plot, Terrain::Snow, false);
    assert!(site(w.state()).is_err());
    w.set_terrain(plot, Terrain::Grassland, true);
    site(w.state()).unwrap();
    w.set_terrain(plot, Terrain::Grassland, false);
    w.set_feature(plot, Feature::Floodplains);
    site(w.state()).unwrap();
    w.set_improvement(plot, d.kind);
    assert!(economy::improvement_site(r, w.state(), owner, PlotId::new(46), d.kind).is_err());
    let yields = |s: &GameState| {
        let y = economy::plot_yields(r, s, plot, Some(owner));
        (y.culture, y.faith)
    };
    assert_eq!(yields(w.state()), (200, 100));
    let civic = r
        .civics
        .iter()
        .find(|d| d.key == "natural_history")
        .unwrap()
        .kind;
    w.player_mut(owner).unwrap().insert_civic(civic);
    let bath = r
        .wonders
        .iter()
        .find(|d| d.key == "great_bath")
        .unwrap()
        .kind;
    for (p, k) in [(46, bath), (66, i.pyramids)] {
        w.complete_wonder(k, city, PlotId::new(p));
        assert_eq!(yields(w.state()), (300, 300));
    }
    for p in [46, 66] {
        w.set_wonder_pillaged(PlotId::new(p), true);
    }
    assert_eq!(yields(w.state()), (300, 100));
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, &mut w, &rt, city, ProductionItem::Building(i.monument));
    assert_eq!(
        w.state().players().get(owner).unwrap().culture_overflow,
        900
    );
    w.pillage_building(city, i.monument);
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::RepairBuilding(i.monument),
    );
    assert_eq!(
        w.state().players().get(owner).unwrap().culture_overflow,
        900
    );
}
