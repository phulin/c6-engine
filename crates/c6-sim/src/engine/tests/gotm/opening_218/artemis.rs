//! T65 placement and T68 completion with controlled orders.
use super::*;
use c6_core::CityId;
use c6_state::WorldMut;

pub(super) fn item() -> ProductionItem {
    let (r, _) = stock_rules();
    let kind = r
        .wonders
        .iter()
        .find(|d| d.collection_index == 91)
        .unwrap()
        .kind;
    ProductionItem::Wonder {
        kind,
        plot: PlotId::new(3651),
    }
}

pub(super) fn step(w: &mut WorldMut<'_>, pair: &Value, city: CityId, second: CityId, t: usize) {
    let (r, _) = stock_rules();
    let a = PlayerId::new(0);
    let p = PlotId::new;
    let history = report(pair, &pair["cities"][0]);
    assert_eq!(
        pair["artemis_sites"],
        serde_json::json!([3735, 3564, 3565, 3568, 3654])
    );
    let artemis = item();
    if (66..=67).contains(&t) {
        assert_eq!(history["Production"][t.to_string()], 18);
        let q = w.state().cities().get(city).unwrap().queue[0];
        let invested = 18 * (t as i32 - 65);
        assert_eq!(q.progress * 64 + i32::from(q.fraction), invested * 322 * 25);
    }
    match t {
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
            // Keep the second credit until after growth in a parallel control.
            let mut late = w.state().clone();
            let mut log = DeltaLog::new();
            let mut alt = late.world_mut(&mut log);
            alt.set_turn(68);
            let rt = SimRuntime::rebuild(alt.state());
            assert_eq!(
                economy::settle_city_activation(r, &mut alt, &rt, city),
                None
            );
            progression::grant_technology(r, &mut alt, a, stock_rules().1.horseback_riding);
            assert_eq!(harvest_stone(&mut alt, pair, city, 3649, 47), Some(artemis));
            let c = alt.state().cities().get(city).unwrap();
            assert_eq!((c.population, c.food_stored, c.food_fraction), (7, 7600, 0));

            assert_eq!(harvest_stone(w, pair, city, 3649, 45), None);
            let q = w.state().cities().get(city).unwrap().queue[0];
            assert_eq!(q.progress * 64 + i32::from(q.fraction), 126 * 322 * 25);
        }
        68 => {
            assert_eq!(economy::city_housing(r, w.state(), city), 12);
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
