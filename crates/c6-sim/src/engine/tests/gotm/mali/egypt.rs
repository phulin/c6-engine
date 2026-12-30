//! Seat 3. The ledger and the surviving location arrays supply different coordinates.
use super::*;
use crate::state::MomentKey;
use crate::world::spawn_unit;
use c6_core::{BuildingKind, CivicKind, UnitKind};

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_ramses_early_moments() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(3);
    crate::traits::initialize(&mut w, owner, r.leader(Some(Leader::Ramses)).unwrap());
    let mut found = |turn, site| {
        w.set_turn(turn);
        let p = PlotId::new(site);
        let settler = spawn_unit(&mut w, owner, UnitKind::Settler, p, None);
        crate::lifecycle::apply_found_city(&mut w, owner, settler, p, String::new())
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
    let builder = spawn_unit(&mut w, owner, UnitKind::Builder, plot, None);
    assert!(economy::can_build_improvement(r, w.state(), owner, builder, kind).is_err());
    w.player_mut(owner)
        .unwrap()
        .civics
        .insert(CivicKind::Craftsmanship.index());
    let score = |s: &GameState| s.players().get(owner).unwrap().ages.era_score;
    let before = score(w.state());
    let site = economy::can_build_improvement(r, w.state(), owner, builder, kind).unwrap();
    economy::apply_build_improvement(&mut w, builder, site, kind);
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
    economy::complete_item(&mut w, capital, ProductionItem::Wonder { kind: bath, plot });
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
        .techs
        .insert(r.unit(unit).prereq_tech.unwrap().index());
    for k in [unit, UnitKind::HeavyChariot] {
        economy::can_produce(r, w.state(), capital, ProductionItem::Unit(k)).unwrap();
    }
    let before = score(w.state());
    let id = spawn_unit(&mut w, owner, unit, PlotId::new(3830), None);
    crate::progression::unit_created(&mut w, id);
    assert_eq!(score(w.state()), before + 4);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::UniqueUnit(unit)))
    );
}

#[test]
fn gotm_226_ramses_and_sphinx_conditions() {
    let r = stock_rules();
    let (mut s, city) = synthetic_capital();
    let owner = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let d = r.improvements.iter().find(|d| d.key == "sphinx").unwrap();
    let plot = PlotId::new(56);
    let site = |s: &GameState| economy::improvement_site(r, s, owner, plot, d.kind);
    w.player_mut(owner)
        .unwrap()
        .civics
        .insert(CivicKind::Craftsmanship.index());
    assert!(site(w.state()).is_err());
    w.player_mut(owner).unwrap().leader = Some(Leader::Ramses);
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
    w.player_mut(owner).unwrap().civics.insert(civic.index());
    let bath = r
        .wonders
        .iter()
        .find(|d| d.key == "great_bath")
        .unwrap()
        .kind;
    for (p, k) in [(46, bath), (66, c6_core::WonderKind::Pyramids)] {
        w.complete_wonder(k, city, PlotId::new(p));
        assert_eq!(yields(w.state()), (300, 300));
    }
    for p in [46, 66] {
        w.set_wonder_pillaged(PlotId::new(p), true);
    }
    assert_eq!(yields(w.state()), (300, 100));
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::Building(BuildingKind::Monument),
    );
    assert_eq!(
        w.state().players().get(owner).unwrap().culture_overflow,
        900
    );
    w.pillage_building(city, BuildingKind::Monument);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::RepairBuilding(BuildingKind::Monument),
    );
    assert_eq!(
        w.state().players().get(owner).unwrap().culture_overflow,
        900
    );
}
