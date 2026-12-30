//! XP2 AI value arithmetic. Monetary values and discount rates are Q8,
//! while city and plot yields arrive from the view in hundredths.
use c6_core::{PlotId, Yields};
use c6_sim::BuilderAction;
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
    city: c6_view::ProductionForecast<'_>,
    delta: i32,
    discount: i32,
    turns: i32,
) -> i32 {
    let net = city.net_amenities();
    let before = economy::amenity_modifiers(net).1;
    let after = economy::amenity_modifiers(net + delta).1;
    let mut value = delta * ONE;
    if before != after {
        let mut y = city.yields();
        y.food = 0;
        let ratio = div(100 + after, 100 + before) - ONE;
        value = (((after - before) / 10) * ONE + mul(normalize(y), ratio)).max(value);
    }
    income(value, discount, turns) - value
}

/// CityBuild's growth inputs come from one observation. Reuse them across
/// both endpoints without rounding an interval as a single income stream.
#[derive(Clone, Copy)]
pub(super) struct Housing {
    speed: c6_rules::GameSpeed,
    population: u16,
    stored: i32,
    housing: i32,
    surplus: i32,
    growth: i32,
}
impl Housing {
    pub(super) fn forecast(v: &PlayerView<'_>, f: c6_view::ProductionForecast<'_>) -> Self {
        Self::new(v, f.city(), f.yields().food, f.net_amenities())
    }
    pub(super) fn new(
        v: &PlayerView<'_>,
        c: &c6_sim::state::City,
        food: i32,
        amenities: i32,
    ) -> Self {
        Self {
            speed: v.game_speed(),
            population: c.population,
            stored: c.food_stored,
            housing: v.city_housing(c.id).unwrap_or_default(),
            surplus: (food - 200 * i32::from(c.population)) * ONE / 100,
            growth: 100 + economy::amenity_modifiers(amenities).0,
        }
    }
    pub(super) fn interval(self, delta: i32, discount: i32, start: i32, end: i32) -> i32 {
        self.value(delta, discount, end) - self.value(delta, discount, start)
    }
    /// Later population increases consume two additional food each.
    pub(super) fn value(self, delta: i32, discount: i32, turns: i32) -> i32 {
        let mut pop = self.population;
        let base = self.surplus;
        if base <= 0 {
            return 0;
        }
        let factor =
            |extra, pop| economy::housing_growth_percent(self.housing + extra, pop) * ONE / 100;
        let mut current = factor(0, pop);
        let threshold = |pop| economy::food_threshold_at_speed(pop, self.speed);
        let growth = self.growth;
        let rate = mul(current, base) * growth / ONE;
        let mut boundary = if rate > 0 {
            (threshold(pop) - self.stored + rate - 1).max(0) / rate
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
}

pub(crate) fn harvest(
    v: &PlayerView<'_>,
    plot: PlotId,
    action: BuilderAction,
    discount: i32,
    start: i32,
    end: i32,
) -> Option<i32> {
    if action == BuilderAction::RemoveImprovement {
        return Some(0);
    }
    let credit = v.harvest_credit(plot, action)?;
    let m = v.remembered_plot(plot)?;
    let mut lost = match action {
        BuilderAction::HarvestResource => normalize(v.rules().resource(m.resource).yields),
        BuilderAction::RemoveFeature => normalize(m.feature.yield_delta()),
        _ => return Some(0),
    };
    // Cutting Woods loses one appeal on adjacent housing districts.
    // Removing Marsh or Rainforest reverses the sign.
    if action == BuilderAction::RemoveFeature
        && v.neighbors(plot)
            .into_iter()
            .filter(|p| p.is_some())
            .filter_map(|p| v.remembered_plot(p))
            .any(|m| m.district_kind.is_some() && v.rules().district(m.district_kind).housing > 0)
    {
        use c6_rules::Feature::*;
        lost += match m.feature {
            Woods => 128,
            Rainforest | Marsh => -128,
            _ => 0,
        };
    }
    Some(
        fixed(normalize(credit), discount, start)
            - fixed(v.builder_charge_cost() * ONE, discount, start)
            - (income(lost, discount, end) - income(lost, discount, start)),
    )
}

/// Discount a single future payment. The negative cubic coefficient
/// truncates downwards in XP2's floating-point to Q8 conversion.
pub(crate) fn fixed(initial: i32, discount: i32, turns: i32) -> i32 {
    if turns < 0 {
        return 0;
    }
    if turns == 0 {
        return initial;
    }
    let first = mul(discount * turns, 2);
    let second = mul(mul(first, discount) * (turns - 1), 2);
    let third = mul(mul(second, discount) * (turns - 2), 2);
    let factor = (ONE - first + mul(second, 128) + mul(third, -43)).max(0);
    if factor > ONE {
        0
    } else {
        mul(initial, factor)
    }
}

/// Existing production lost on district placement. Only harvestable bonus
/// resources reach this branch and have zero GainResourceValue.
pub(super) fn intact(
    v: &PlayerView<'_>,
    housing: impl FnOnce() -> Housing,
    plot: PlotId,
    discount: i32,
    start: i32,
    end: i32,
) -> Option<i32> {
    let m = v.remembered_plot(plot)?;
    if m.improvement.is_none() || m.improvement_pillaged {
        return Some(0);
    }
    let horizon = v.improvement_horizon(plot, end)?;
    if horizon <= start {
        return Some(0);
    }
    let food = housing().interval(1, discount, start, horizon);
    improvement(v, plot, m.improvement, discount, start, horizon, food)
}

pub(super) fn improvement(
    v: &PlayerView<'_>,
    plot: PlotId,
    kind: c6_core::ImprovementKind,
    discount: i32,
    start: i32,
    end: i32,
    housing: i32,
) -> Option<i32> {
    let d = v.rules().improvement(kind);
    let mut flow = 3 * ONE + normalize(v.improvement_base_yields(plot, kind)?);
    if d.appeal_tourism || d.science_from_appeal_percent != 0 {
        let appeal = v.worker_appeal(plot)?;
        // ValueManager normalizes the fractional yield before discounting.
        // Actual tile income instead truncates to a whole yield.
        if d.seaside_resort {
            flow += appeal * ONE / 2;
        }
        flow += appeal * (d.science_from_appeal_percent * ONE / 100);
    }
    // MinorCivPseudoYields suppresses tourism in city-states. Free Cities
    // value all improvement tourism sources with the same era weighting.
    if v.player().kind == c6_sim::state::PlayerKind::FreeCities {
        let early = (c6_rules::Era::Modern as i32 - v.player().era as i32).max(0);
        flow += v.worker_improvement_tourism(plot, kind)? * ((10 - early) * ONE / 10);
    }
    Some(
        income(flow, discount, end) - income(flow, discount, start)
            + housing * d.housing_hundredths / 100,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worker_single_payments_and_recurring_values_use_distinct_q8_discount_terms() {
        let discount = 2 * ONE;
        assert_eq!(fixed(100 * ONE, discount, 0), 100 * ONE);
        assert_eq!(fixed(100 * ONE, discount, 10), 21_800);
        assert_eq!(income(ONE, discount, 0), ONE);
        assert_eq!(income(ONE, discount, 100), 10_834);
        assert_eq!(income(ONE, 0, 100), 100 * ONE);
    }

    #[test]
    fn housing_uses_separately_rounded_endpoints_including_turn_zero() {
        let h = Housing {
            speed: c6_rules::GameSpeed::Standard,
            population: 8,
            stored: 0,
            housing: 9,
            surplus: 257,
            growth: 100,
        };
        // One free housing slot halves growth. Q8 truncates 257 / 2 before doubling.
        let discount = 2 * ONE;
        assert_eq!(
            h.interval(1, discount, 0, 10),
            income(256, discount, 10) - 256
        );
        assert_eq!(
            h.interval(1, discount, 3, 10),
            income(256, discount, 10) - income(256, discount, 3)
        );
        assert_eq!(Housing { surplus: 0, ..h }.interval(1, discount, 3, 10), 0);
    }
}

#[cfg(test)]
mod appeal_tests {
    use super::*;
    use c6_core::{PlayerId, UnitId};
    use c6_rules::{Era, Terrain, stock_rules};
    use c6_sim::state::{Board, GameState, Player, PlayerKind};
    use c6_sim::{SimRuntime, lifecycle, visibility};

    #[test]
    fn minor_resort_values_use_current_appeal_and_distinct_tourism_priorities() {
        resort_values(false);
    }

    #[test]
    fn local_improvement_tourism_affects_free_city_resort_value() {
        resort_values(true);
    }

    fn resort_values(bridge: bool) {
        let (r, ids) = stock_rules();
        let resort = r
            .improvements
            .iter()
            .find(|d| d.seaside_resort)
            .unwrap()
            .kind;
        let science = r
            .improvements
            .iter()
            .find(|d| d.science_from_appeal_percent != 0)
            .unwrap();
        assert_eq!(science.science_from_appeal_percent, 50);
        for (kind, era, tourism) in [
            (PlayerKind::CityState, Era::Modern, 0),
            (PlayerKind::FreeCities, Era::Industrial, 230),
            (PlayerKind::FreeCities, Era::Information, 256),
        ] {
            let mut s = GameState::new(
                1,
                1,
                200,
                Board::new(10, 10, false, Terrain::Grassland),
                r.wonders.len(),
            );
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
            let actor = w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                kind,
                100,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                ids.chiefdom,
            ));
            let center = PlotId::new(55);
            let city = lifecycle::apply_found_city(
                ids,
                &mut w,
                actor,
                UnitId::NONE,
                center,
                String::new(),
            );
            if bridge {
                let wonder = r.wonders.iter().find(|w| w.bridge).unwrap();
                w.complete_wonder(wonder.kind, city, PlotId::new(45));
            }
            w.player_mut(actor).unwrap().set_era(era);
            let site = PlotId::new(56);
            for p in w.state().board().geometry().neighbors_raw(site) {
                if p != center {
                    w.set_terrain(p, Terrain::Coast, false);
                }
            }
            let rt = SimRuntime::rebuild(w.state());
            visibility::refresh_all(&mut w);
            let v = PlayerView::new(c6_sim::World::from_parts(r, &s, &rt), ids, actor).unwrap();
            // An undiscounted two-turn horizon minus the turn-zero principal.
            let value = |k| improvement(&v, site, k, 0, 0, 2, 0).unwrap();
            let appeal = if bridge { 9 } else { 5 };
            let factor = if bridge { 2 } else { 1 };
            assert_eq!(
                value(resort),
                3 * ONE + appeal * (ONE / 2 + tourism * factor)
            );
            assert_eq!(
                value(science.kind),
                3 * ONE + normalize(science.yields) + appeal * ONE / 2
            );

            // Forecasts use the current plot even before Flight. A Colossal
            // Head contributes its developed Faith until pillage.
            let head = r
                .improvements
                .iter()
                .find(|d| d.city_state == Some(c6_rules::CityState::LaVenta))
                .unwrap();
            let mut w = s.world_mut(&mut context);
            w.set_improvement(site, head.kind);
            let rt = SimRuntime::rebuild(w.state());
            let v = PlayerView::new(c6_sim::World::from_parts(r, &s, &rt), ids, actor).unwrap();
            let base = 3 * ONE + normalize(head.yields);
            assert_eq!(
                improvement(&v, site, head.kind, 0, 0, 2, 0),
                Some(base + 2 * tourism * factor)
            );
            let mut w = s.world_mut(&mut context);
            w.set_improvement_pillaged(site, true);
            let rt = SimRuntime::rebuild(w.state());
            let v = PlayerView::new(c6_sim::World::from_parts(r, &s, &rt), ids, actor).unwrap();
            assert_eq!(improvement(&v, site, head.kind, 0, 0, 2, 0), Some(base));
            let mut w = s.world_mut(&mut context);
            w.set_improvement(site, science.kind);
            let rt = SimRuntime::rebuild(w.state());
            let v = PlayerView::new(c6_sim::World::from_parts(r, &s, &rt), ids, actor).unwrap();
            assert_eq!(
                v.worker_improvement_tourism(site, ids.plantation),
                Some(2 * factor)
            );
            assert_eq!(v.worker_improvement_tourism(site, ids.mine), Some(0));
        }
    }
}
