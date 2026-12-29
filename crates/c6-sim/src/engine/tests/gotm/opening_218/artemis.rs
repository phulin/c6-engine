//! T65 placement and T68 completion with controlled orders.
use super::*;
use c6_core::CityId;
use c6_state::WorldMut;
use progression::government;

pub(super) fn step(w: &mut WorldMut<'_>, pair: &Value, city: CityId, second: CityId, t: usize) {
    let (r, i) = stock_rules();
    let a = PlayerId::new(0);
    let p = PlotId::new;
    let history = report(pair, &pair["cities"][0]);
    assert_eq!(
        pair["artemis_sites"],
        serde_json::json!([3735, 3564, 3565, 3568, 3654])
    );
    let kind = r
        .wonders
        .iter()
        .find(|d| d.collection_index == 91)
        .unwrap()
        .kind;
    let artemis = ProductionItem::Wonder {
        kind,
        plot: p(3651),
    };
    if (66..=68).contains(&t) {
        let rt = SimRuntime::rebuild(w.state());
        let amount = num(&history["Production"][t.to_string()]) as i32;
        assert_eq!(amount, 18);
        assert_eq!(
            economy::credit_production(r, w, &rt, city, amount * 100),
            None
        );
        let q = w.state().cities().get(city).unwrap().queue[0];
        let invested = 18 * (t as i32 - 65) + if t == 68 { 45 } else { 0 };
        assert_eq!(q.progress * 64 + i32::from(q.fraction), invested * 322 * 25);
    }
    match t {
        64 => {
            // Corvée is a control. Only the Charismatic Leader enactment
            // survives the era filter on this turn.
            let mut cards = w.state().players().get(a).unwrap().active_policies.clone();
            let corvee = r.policies.iter().find(|d| d.key == "corvee").unwrap().kind;
            *cards.iter_mut().find(|k| **k == i.colonization).unwrap() = corvee;
            government::prepare(
                r,
                w.state(),
                w.state().players().get(a).unwrap(),
                government::Loadout::Auto(&cards),
            )
            .unwrap()
            .unwrap()
            .apply(r, w, a);
        }
        65 => {
            assert_eq!(
                pair["end"]["plots"][3651]["wonder_type"],
                "BUILDING_TEMPLE_ARTEMIS"
            );
            w.claim_plot_for_city(city, p(3651));
            w.edit_city(city, |c| {
                c.production_overflow = 0;
                c.overflow_fraction = 0;
            });
            order(w, city, artemis);
            let c = w.state().cities().get(city).unwrap();
            // Preview the reported rate with a hypothetical extra 25%.
            // The extra adds to Corvée. Autocracy applies only to actual credits.
            assert_eq!(
                economy::production_turns_with_bonus(r, w.state(), c, artemis, 1800, 25),
                Some(8)
            );
        }
        67 => {
            assert_eq!(harvest_stone(w, pair, city, 3566, 45), None);
        }
        68 => {
            let housing = economy::city_housing(r, w.state(), city);
            let before = w.state().players().get(a).unwrap().ages.era_score;
            for id in [city, second] {
                assert_eq!(economy::city_amenities(r, w.state(), id).improvements, 0);
            }
            assert_eq!(harvest_stone(w, pair, city, 3649, 47), Some(artemis));
            assert_eq!(economy::city_housing(r, w.state(), city), housing + 3);
            assert_eq!(
                w.state().players().get(a).unwrap().ages.era_score - before,
                3
            );
            for (id, n) in [(city, 3), (second, 2)] {
                assert_eq!(economy::city_amenities(r, w.state(), id).improvements, n);
            }
            assert_eq!(
                history["Tourism"]["69"],
                progression::culture::city_tourism_per_turn(r, w.state(), city).unwrap()
            );
        }

        _ => {}
    }
}

// Both Stone deposits disappear by submission. Their use and the two
// harvest dates are controls, independent of the recorded wonder dates.
fn harvest_stone(
    w: &mut c6_state::WorldMut<'_>,
    pair: &Value,
    city: c6_core::CityId,
    index: usize,
    amount: i32,
) -> Option<ProductionItem> {
    let (r, i) = stock_rules();
    let plot = PlotId::new(index as u32);
    let a = PlayerId::new(0);
    assert_eq!(pair["start"]["plots"][index]["r"], "RESOURCE_STONE");
    assert!(pair["end"]["plots"][index]["r"].is_null());
    if w.state().board().city_owner(plot).is_none() {
        w.claim_plot_for_city(city, plot);
    }
    let unit = world::spawn_unit(r, w, a, i.builder, plot, None);
    let plan = economy::actions::prepare_builder_action(
        r,
        w.state(),
        a,
        unit,
        economy::actions::BuilderAction::HarvestResource,
    )
    .unwrap();
    assert_eq!(plan.city, city);
    assert_eq!(plan.yields.production, amount * 100);
    let rt = SimRuntime::rebuild(w.state());
    economy::actions::apply_builder_action(r, w, &rt, a, plan)
}
