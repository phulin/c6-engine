//! Conditional orders spanning two pairs of Campus Grants. Opening
//! overflow is an input for each independent stretch of the ledger.
use super::*;
use c6_core::TechKind;

fn start(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem, overflow: i64) {
    w.edit_city(city, |c| {
        assert!(c.queue.is_empty());
        c.production_overflow = (overflow * TICK / 64) as i32;
        c.overflow_fraction = (overflow * TICK % 64) as u8;
    });
    order(w, city, item);
}

pub(super) fn production(
    opening: &mut economy::OpeningYields,
    report: &Value,
    turn: usize,
    base: i64,
) {
    let rate = base * 256 * 120 / 100;
    assert_eq!(report["Production"][turn.to_string()], rate / 256);
    opening.production_q8 = rate;
    opening.overflow_cap_q8 = rate;
}

fn activate(
    w: &mut WorldMut<'_>,
    city: CityId,
    report: &Value,
    turn: usize,
    base: i64,
) -> Option<ProductionItem> {
    let r = stock_rules();
    // Keep the supplied population and jobs separate from the build test.
    let jobs = w.state().cities().get(city).unwrap().worked_plots.clone();
    w.edit_city(city, |c| {
        c.food_stored = 0;
        c.food_fraction = 0;
    });
    let mut opening =
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), city);
    production(&mut opening, report, turn, base);
    let result = economy::settle_opening(w, city, opening, crate::Activation::Live).unwrap();
    w.edit_city(city, |c| c.worked_plots = jobs);
    result.completed
}

fn chop(w: &mut WorldMut<'_>, pair: &Value, city: CityId, site: u32) -> Option<ProductionItem> {
    use economy::actions::*;
    let r = stock_rules();
    let plot = PlotId::new(site);
    assert_eq!(pair["start"]["plots"][site as usize]["f"], "FEATURE_FOREST");
    assert!(pair["end"]["plots"][site as usize]["f"].is_null());
    assert_eq!(
        pair["end"]["plots"][site as usize]["oc"],
        pair["cities"][1]["id"]
    );
    w.transfer_territory(city, plot);
    let unit = crate::world::spawn_unit(w, A, c6_core::UnitKind::Builder, plot, None);
    let plan = prepare_builder_action(r, w.state(), A, unit, BuilderAction::RemoveFeature).unwrap();
    assert_eq!((plan.city, plan.yields.production), (city, 8600));
    apply_builder_action(w, A, plan)
}

pub(super) fn run(
    w: &mut WorldMut<'_>,
    pair: &Value,
    t: usize,
    cities: &[CityId],
    history: &[&Value],
    project: ProductionItem,
) {
    let r = stock_rules();
    let (capital, second) = (cities[0], cities[1]);
    let plot = PlotId::new(3172);
    let harbor = ProductionItem::District {
        kind: c6_core::DistrictKind::Harbor,
        plot,
    };
    if t == 109 {
        // Only the counts and the Harbor prerequisite constrain the price.
        let p = w.player_mut(A).unwrap();
        for tech in [
            TechKind::CelestialNavigation,
            TechKind::Astrology,
            TechKind::Shipbuilding,
            TechKind::Castles,
            TechKind::Cartography,
        ] {
            p.techs.insert(tech.index());
        }
        for key in ["education", "buttress", "astronomy"] {
            p.techs
                .insert(r.techs.iter().find(|d| d.key == key).unwrap().kind.index());
        }
        w.edit_city(capital, |c| c.queue.clear());
        start(w, capital, project, 10084);
    }
    if t == 112 {
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Printing.index());
    }
    for (turn, key) in [
        (116, "military_tactics"),
        (119, "mass_production"),
        (120, "square_rigging"),
    ] {
        if turn == t {
            w.player_mut(A)
                .unwrap()
                .techs
                .insert(r.techs.iter().find(|d| d.key == key).unwrap().kind.index());
        }
    }
    assert_eq!(
        pair["turns"][t]["techs"],
        w.state().players().get(A).unwrap().techs.count()
    );
    if t == 115 {
        start(w, capital, project, 7731);
    }
    if (110..=112).contains(&t) || (115..=118).contains(&t) {
        let result = activate(
            w,
            capital,
            history[0],
            t,
            if matches!(t, 112 | 118) { 46 } else { 42 },
        );
        assert_eq!(result, matches!(t, 111 | 117).then_some(project));
    }
    if t == 111 {
        start(w, second, project, 7588);
    }
    if t == 114 {
        order(w, second, project);
    }
    if (111..=120).contains(&t) {
        let result = activate(w, second, history[1], t, if t < 117 { 37 } else { 40 });
        let lighthouse = ProductionItem::Building(c6_core::BuildingKind::Lighthouse);
        assert_eq!(
            result,
            match t {
                113 => Some(project),
                120 => Some(lighthouse),
                _ => None,
            }
        );
        if t == 116 {
            assert_eq!(chop(w, pair, second, 3335), Some(project));
            w.transfer_territory(second, plot);
            order(w, second, harbor);
            let id = w.state().board().district(plot).unwrap();
            let cost = w.state().districts().get(id).unwrap().construction_cost;
            assert_eq!(pair["district_prices"]["3172"], cost);
            assert_eq!(cost, 233);
            assert_eq!(history[1]["DistrictsConstructed"]["116"], 4);
            assert_eq!(history[1]["DistrictsConstructed"]["117"], 5);
        }
        if t == 118 {
            assert_eq!(chop(w, pair, second, 3088), Some(harbor));
            order(w, second, lighthouse);
        }
    }
    let ProductionItem::Project(kind) = project else {
        unreachable!()
    };
    let completed = w
        .state()
        .players()
        .get(A)
        .unwrap()
        .project_completions(kind);
    assert_eq!(
        completed,
        [111, 113, 116, 117]
            .into_iter()
            .filter(|&end| end <= t)
            .count() as u32
    );
    assert_eq!(pair["project_counts"]["ENHANCE_DISTRICT_CAMPUS"], 38);
    if t == 116 {
        let c = w.state().cities().get(second).unwrap();
        assert_eq!(
            c.project_yields_q8[c6_rules::ProjectYield::Science as usize],
            4955
        );
        assert_eq!(c.production_overflow / 100, 77);
    }
    for &city in cities {
        w.edit_city(city, |c| c.luxury_amenities = 10);
    }
}
