//! XP2 AI value arithmetic. Monetary values and discount rates are Q8,
//! while city and plot yields arrive from the view in hundredths.
use c6_core::{CityId, Yields};
use c6_sim::economy;
use c6_view::PlayerView;

const ONE: i32 = 256;
fn mul(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 8) as i32
}
fn div(a: i32, b: i32) -> i32 {
    ((i64::from(a) << 8) / i64::from(b)) as i32
}
fn percent(a: i32, b: i32) -> i32 {
    (i64::from(a) * i64::from(b) / 25600) as i32
}

pub(crate) fn normalize(y: Yields) -> i32 {
    let q = |x: i32| x * ONE / 100;
    q(y.food) + q(y.production) + q(y.gold) / 2 + q(y.culture) + q(y.faith) + q(y.science)
}

/// ValueManager::DiscountIncomeStream uses a third-order expansion with
/// truncation at each percentage step. The zero-turn term is the principal.
pub(crate) fn income(initial: i32, discount: i32, turns: i32) -> i32 {
    if turns < 0 {
        return 0;
    }
    if turns == 0 {
        return initial;
    }
    if discount == 0 {
        return initial * turns;
    }
    if discount >= 50 * ONE || mul(discount * turns, 2) >= 10 * ONE {
        return div(initial, mul(discount, 2));
    }
    let n = turns.min(400);
    let linear = percent(n * ONE, discount);
    let quadratic = percent(linear, discount) * (n - 1);
    let cubic = percent(quadratic, discount) * (n - 2);
    // FixedPoint(0.16667) truncates to 42/256.
    let base = ONE + linear + quadratic / 2 + mul(cubic, 42);
    if base < ONE {
        return 0;
    }
    div(mul(initial, base - ONE), percent(base, discount).max(2))
}

pub(crate) fn amenity(
    v: &PlayerView<'_>,
    city: CityId,
    delta: i32,
    discount: i32,
    turns: i32,
) -> i32 {
    let Some(net) = v.city_net_amenities(city) else {
        return 0;
    };
    let before = economy::amenity_modifiers(net).1;
    let after = economy::amenity_modifiers(net + delta).1;
    let mut value = delta * ONE;
    if before != after {
        let mut y = v.city_yields(city);
        y.food = 0;
        let ratio = div(100 + after, 100 + before) - ONE;
        value = (((after - before) / 10) * ONE + mul(normalize(y), ratio)).max(value);
    }
    income(value, discount, turns) - value
}

/// CityBuild projects food loss only when the housing growth band changes.
/// Later population increases consume two additional food each.
pub(crate) fn housing(
    v: &PlayerView<'_>,
    city: CityId,
    delta: i32,
    discount: i32,
    turns: i32,
) -> i32 {
    let Some(h) = v.city_housing(city) else {
        return 0;
    };
    let Some((_, c)) = v.owned_cities().find(|(id, _)| *id == city) else {
        return 0;
    };
    let mut pop = c.population;
    let base = (v.city_yields(city).food - 200 * i32::from(pop)) * ONE / 100;
    if base <= 0 {
        return 0;
    }
    let factor = |extra, pop| economy::housing_growth_percent(h + extra, pop) * ONE / 100;
    let mut current = factor(0, pop);
    let threshold = |pop| economy::food_threshold_at_speed(pop, v.game_speed());
    let growth = 100 + economy::amenity_modifiers(v.city_net_amenities(city).unwrap_or_default()).0;
    let rate = mul(current, base) * growth / ONE;
    let mut boundary = if rate > 0 {
        (threshold(pop) - c.food_stored + rate - 1).max(0) / rate
    } else {
        i32::MAX
    };
    let mut projected = base;
    let mut lost = mul(base, ONE - current);
    let mut bonus = 2 * (lost - mul(base, ONE - factor(delta, pop)));
    let mut start = 0;
    let mut total = 0;
    while boundary < 100 && boundary < turns {
        pop += 1;
        let next = factor(0, pop);
        if current != next {
            total += income(bonus, discount, boundary) - income(bonus, discount, start);
            current = next;
            start = boundary;
            lost = mul(projected, ONE - current);
            bonus = 2 * (lost - mul(base, ONE - factor(delta, pop)));
        }
        let growth = mul(projected, current);
        if growth <= 0 {
            break;
        }
        boundary += threshold(pop) * ONE / 100 / growth;
        projected = (projected - 2 * ONE).max(0);
    }
    if lost > 0 {
        total += income(bonus, discount, turns) - income(bonus, discount, start)
    }
    total
}
