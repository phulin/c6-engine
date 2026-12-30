//! Controlled T49 purchase and T50 Governor Title. The save dates
//! neither the Iron claim nor its Mine, and records no posting orders.
use super::*;
use crate::WorldMut;
use c6_core::CityId;
use c6_core::ImprovementKind;
use c6_rules::{GovernorKind::Pingala, GovernorPromotion::Connoisseur};

pub(super) fn mine(d: &Value, w: &mut WorldMut<'_>, second: CityId) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let site = PlotId::new(2488);
    let row = &d["cities"][1];
    assert_eq!(d["start"]["plots"][2488]["r"], "RESOURCE_IRON");
    assert_eq!(d["end"]["plots"][2488]["im"], "IMPROVEMENT_MINE");
    assert_eq!(d["end"]["plots"][2488]["oc"], row["id"]);
    let bridge = PlotId::new(num(&row["districts"][0]["plot"]));
    assert_eq!(bridge, PlotId::new(2572));
    // Supply ownership of the future Hub site. No order or build
    // date follows from final ownership. Use the eight technologies
    // to quote the third ring, including the Iron reveal.
    if w.state().board().owner(bridge).is_none() {
        economy::borders::annex(w, second, bridge);
    }
    for key in ["mining", "bronze_working", "writing", "currency", "archery"] {
        let tech = r.techs.iter().find(|t| t.key == key).unwrap().kind;
        w.player_mut(actor).unwrap().techs.insert(tech.index());
    }
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(p.techs.count(), d["turns"][48]["stats"]["TechsAcquired"]);
    assert!(economy::purchasable_plots(r, w.state(), actor, second).any(|q| q == site));
    let cost = economy::plot_purchase_cost(r, w.state(), actor, second, site).unwrap();
    assert_eq!(cost, 10500);
    // The observed balance can fund the quote. Do not carry the
    // hypothetical transaction forward as a recovered expenditure.
    let balance = (d["graphs"]["TOTALGOLD"][48][1].as_f64().unwrap() * 256.) as i64
        * crate::state::income::TICK;
    w.set_treasury_precise(actor, balance, 0);
    economy::purchase_plot(w, second, site, cost);
    let works = |s: &GameState| s.cities().get(second).unwrap().worked_plots.contains(&site);
    assert!(!works(w.state()));
    let boosted = |s: &GameState| {
        s.players()
            .get(actor)
            .unwrap()
            .tech_boosts
            .contains(c6_core::TechKind::IronWorking.index())
    };
    assert!(!boosted(w.state()));
    let builder = crate::world::spawn_unit(w, actor, c6_core::UnitKind::Builder, site, None);
    assert_eq!(
        economy::can_build_improvement(r, w.state(), actor, builder, ImprovementKind::Mine),
        Ok(site)
    );
    economy::apply_build_improvement(w, builder, site, ImprovementKind::Mine);
    assert!(boosted(w.state()));
    assert!(works(w.state()));
}

pub(super) fn educator(d: &Value, w: &mut WorldMut<'_>, capital: CityId) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    assert_eq!(d["graphs"]["GOVERNORS"][2][0], 50);
    w.assign_governor(actor, Pingala, capital);
    let e = report(d, &d["cities"][0]);
    let output = |s: &GameState| {
        let y = economy::opening_yields(&mut modifiers::YieldBatch::new(r, s), capital);
        [y.income.science, y.income.culture]
    };
    let observed = |t: usize| {
        ["SCIENCEPERTURN", "CULTURE"]
            .map(|key| (d["graphs"][key][t - 1][1].as_f64().unwrap() * 256.) as i64)
    };
    // Hold capital jobs fixed, supplying the recorded population.
    // Other cities grow on T56, so compare absolute capital readings
    // and isolate the Librarian effect on the T55 base.
    for t in 51..=62 {
        w.set_turn(t);
        w.edit_city(capital, |c| {
            c.population = num(&e["Population"][t.to_string()]) as _
        });
        w.advance_governors(actor);
        assert_eq!(
            w.state()
                .players()
                .get(actor)
                .unwrap()
                .is_established(Pingala),
            t >= 55
        );
        if t == 54 {
            economy::create_building(w, capital, c6_core::BuildingKind::Monument);
        }
        if t == 55 {
            // Supply the surviving Camp for the T55 comparison. Honey
            // provides one amenity in the capital at population five.
            let honey = PlotId::new(2989);
            assert_eq!(d["end"]["plots"][2989]["im"], "IMPROVEMENT_CAMP");
            assert_eq!(economy::city_net_amenities(r, w.state(), capital), -1);
            w.set_improvement_by(honey, ImprovementKind::Camp, Some(actor));
            economy::site_supply_changed(w, honey);
            assert_eq!(economy::city_net_amenities(r, w.state(), capital), 0);
        }
        if (55..62).contains(&t) {
            let y = output(w.state());
            for (q, key) in y.into_iter().zip(["Science", "Culture"]) {
                assert_eq!(q / 256, e[key][(t + 1).to_string()], "{key} T{t}");
            }
        }
    }
    let before = output(w.state());
    let hall = r
        .buildings
        .iter()
        .find(|b| b.key == "gov_wide")
        .unwrap()
        .kind;
    economy::complete_item(w, capital, ProductionItem::Building(hall));
    assert!(
        w.state()
            .players()
            .get(actor)
            .unwrap()
            .can_promote_governor(Connoisseur)
    );
    w.promote_governor(actor, Connoisseur);
    let after = output(w.state());
    for (j, key) in ["Science", "Culture"].into_iter().enumerate() {
        assert_eq!(after[j] / 256, e[key]["63"]);
        assert_eq!(after[j] - before[j], observed(63)[j] - observed(62)[j]);
    }
}
