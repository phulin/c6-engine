use super::*;
use c6_core::CityId;

fn stored(c: &crate::state::City) -> i64 {
    (i64::from(c.food_stored) * 64 + i64::from(c.food_fraction)) / 25
}

// Keep the five T52 workers and vary which one is unforced. This leaves
// all opening yields unchanged while controlling the job lost to training.
pub(super) fn compare(state: &GameState, id: CityId) {
    let r = stock_rules();
    let original = state.cities().get(id).unwrap();
    let item = ProductionItem::Unit(c6_core::UnitKind::Settler);
    assert_eq!(original.worked_plots.len(), 5);
    assert_eq!(economy::city_housing(r, state, id), 8);
    let mut stocks = Vec::new();
    for lost in &original.worked_plots {
        for purchase in [false, true] {
            let mut branch = state.clone();
            let mut context = crate::SimRuntime::setup();
            let mut w = branch.world_mut(&mut context);
            w.edit_city(id, |c| {
                c.locked_plots = c
                    .worked_plots
                    .iter()
                    .copied()
                    .filter(|p| p != lost)
                    .collect();
            });
            if purchase {
                // Isolate the purchase callbacks without assuming a transaction.
                economy::purchases::purchase_with_payment(&mut w, id, item, |w| {
                    let c = w.state().cities().get(id).unwrap();
                    assert_eq!((c.population, stored(c)), (5, stored(original)));
                });
            } else {
                assert_eq!(economy::settle_city_activation(&mut w, id), Some(item));
            }
            let c = w.state().cities().get(id).unwrap();
            assert_eq!(c.population, 4);
            assert!(!c.worked_plots.contains(lost));
            let food = economy::growth_forecast(r, w.state(), id)
                .unwrap()
                .change_q8;
            assert_eq!(
                stored(c),
                stored(original) + if purchase { 0 } else { food }
            );
            if !purchase {
                stocks.push(stored(c));
                eprintln!(
                    "T52 dropped {lost:?}, food {} + {food}, overflow {} + {}/64",
                    stored(original),
                    c.production_overflow,
                    c.overflow_fraction
                );
            }
            let sizes: Vec<_> = context
                .reports()
                .cities
                .as_slice()
                .iter()
                .filter_map(|d| match d {
                    crate::state::Report::CityPopulation(row) if row.city == id => {
                        Some(row.population)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(sizes, if purchase { [5, 4] } else { [4, 4] });
        }
    }
    stocks.sort_unstable();
    assert_eq!(stored(original), 7718);
    assert_eq!(stocks, [8639, 8639, 8946, 8946, 8946]);
}

// Bound the next growth independently of the unknown starting stock.
// Assume the same rate through T67 as in the five-citizen control.
pub(super) fn regrowth(record: &Value, rate: i64) {
    for t in 57..=67 {
        assert_eq!(record["Population"][t.to_string()], 5);
        assert_eq!(record["Food"][t.to_string()], 14);
    }
    assert_eq!(record["Population"]["68"], 6);
    let threshold = i64::from(economy::food_threshold_hundredths(5)) * 256 / 100;
    let needed = threshold - 11 * rate;
    // First crossing the previous threshold on T56 would leave strictly
    // less than one activation's surplus, even at +20 percent growth.
    assert_eq!(needed, 572);
    // Intersect both first-growth windows, carrying the fractional stock
    // from the T56 activation into the next eleven.
    let first = i64::from(economy::food_threshold_hundredths(4)) * 256 / 100;
    let low = first - 4 * rate + needed;
    let high = first - 3 * rate;
    assert_eq!((low, high), (6924, 7580));
}
