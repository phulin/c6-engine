//! District rosters include unfinished sites. The payment branch supplies
//! a governor posting and purchase, neither of which is dated in the record.
use super::*;
use c6_core::DistrictKind;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_niani_seventh_site_and_reserved_purchase() {
    let (pair, mut s, tawdenni) = through_t90();
    let history = series(&pair, 0);
    let sites: Vec<_> = pair["end"]["sites"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|site| site["city"] == history["id"])
        .map(|site| num(&site["plot"]))
        .collect();
    assert_eq!(
        sites,
        [3059, 3058, 2974, 3143, 3142, 2976, 3056, 3060, 2890]
    );
    assert_eq!(history["DistrictsConstructed"]["189"], 6);
    assert_eq!(history["DistrictsConstructed"]["190"], 7);
    assert_eq!(pair["turns"][189]["changes"]["DistrictsConstructed"], 0);
    assert_eq!(history["BuildingsConstructed"]["190"], 14);
    assert_eq!(history["BuildingsConstructed"]["197"], 16);
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = w.state().players().get(ACTOR).unwrap().capital;
    let plot = PlotId::new(3056);
    w.set_turn(189);
    w.player_mut(ACTOR)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Apprenticeship.index());
    w.edit_city(home, |c| {
        c.population = num(&history["Population"]["189"]) as u16
    });
    for (index, n) in [(54, 3143), (96, 2976)] {
        if index == 96 {
            w.transfer_territory(home, PlotId::new(3142));
            district(
                &pair,
                &mut w,
                home,
                3142,
                DistrictKind::TheaterSquare,
                "DISTRICT_THEATER",
            );
        }
        let kind = r
            .wonders
            .iter()
            .find(|d| d.collection_index == index)
            .unwrap()
            .kind;
        let tile = PlotId::new(n);
        w.transfer_territory(home, tile);
        w.complete_wonder(kind, home, tile);
    }
    // Supply the two submitted neighbors before the zone. Their actual
    // construction dates are not needed for the placement comparison.
    district(
        &pair,
        &mut w,
        tawdenni,
        2971,
        DistrictKind::TheaterSquare,
        "DISTRICT_THEATER",
    );
    district(
        &pair,
        &mut w,
        tawdenni,
        2972,
        DistrictKind::Aqueduct,
        "DISTRICT_AQUEDUCT",
    );
    assert!(economy::citizens::can_swap(r, w.state(), ACTOR, home, plot));
    economy::borders::annex(&mut w, home, plot);
    let kind = DistrictKind::IndustrialZone;
    let item = ProductionItem::District { kind, plot };
    let cap =
        |s: &GameState| economy::district_capacity(r, s, s.cities().get(home).unwrap()).available();
    let score = |s: &GameState| crate::lifecycle::live_score(r, s, ACTOR).specialty_districts;
    let before = score(w.state());
    assert_eq!(cap(w.state()), 1);
    economy::citizens::lock(&mut w, home, plot, 1);
    assert!(
        w.state()
            .cities()
            .get(home)
            .unwrap()
            .worked_plots
            .contains(&plot)
    );
    order(&mut w, home, item);
    let c = w.state().cities().get(home).unwrap();
    assert_eq!(c.districts.len() + c.wonder_districts.len(), 7);
    assert!(!c.worked_plots.contains(&plot));
    assert!(!c.locked_plots.contains(&plot));
    let id = w.state().board().district(plot).unwrap();
    assert_eq!(cap(w.state()), 0);
    assert_eq!(score(w.state()), before);
    assert_eq!(
        economy::district_output(r, w.state(), id),
        Some(Yields::ZERO)
    );

    // Supply the recorded Contractor promotion and put Reyna at Niani
    // instead of the final posting in Tawdenni for this isolated branch.
    w.set_turn(196);
    let title = c6_rules::GovernorPromotion::Contractor;
    let g = title.governor();
    w.edit_governors(ACTOR, |gov, posts| {
        gov.earned[g as usize] = 1 | title.bit() | title.prerequisites();
        posts[g as usize] = home;
        gov.sites.push((g, home, 5));
    });
    let price = economy::gold_purchase_cost_hundredths(r, w.state(), home, item).unwrap();
    w.player_mut(ACTOR).unwrap().set_gold(price);
    economy::purchases::purchase_with_payment(&mut w, home, item, |w| {
        w.player_mut(ACTOR).unwrap().change_gold(-price);
    });
    assert_eq!(w.state().board().district(plot), Some(id));
    assert_eq!(score(w.state()), before + 1);
    assert_eq!(
        economy::district_output(r, w.state(), id)
            .unwrap()
            .production,
        300
    );
}
