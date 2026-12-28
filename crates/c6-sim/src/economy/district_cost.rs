//! XP2 district pricing. The discount is a quote made at specific events.
//! A placed district retains its price through research and repairs.
use c6_core::{BitMask64, DistrictKind, PlayerId, PlotId};
use c6_rules::{CompiledRules, DistrictCost};
use c6_state::{GameState, Player, WorldMut};

fn discounts(rules: &CompiledRules, state: &GameState, p: &Player) -> BitMask64 {
    // Stats::GetAverageNumConstructableDistricts only counts specialties.
    // RecomputeCost compares every under-average district to that average,
    // including those which do not consume a population slot.
    let mut specialties = BitMask64::EMPTY;
    let mut eligible = BitMask64::EMPTY;
    for def in &rules.districts {
        if super::sites::unlocked(rules, p, def.kind).is_err() {
            continue;
        }
        if def.specialty {
            specialties.insert(def.kind.index());
        }
        if matches!(def.pricing, DistrictCost::UnderAverage(_)) {
            eligible.insert(def.kind.index());
        }
    }
    let types = specialties.0.count_ones();
    if types == 0 {
        return BitMask64::EMPTY;
    }
    // Pillaged districts count. Sites under construction count against
    // their own type, but do not raise the empire-wide average.
    let mut placed = [0u32; 64];
    let mut completed = 0u32;
    for &cid in &p.cities {
        let Some(c) = state.cities().get(cid) else {
            continue;
        };
        for &id in &c.districts {
            if let Some(d) = state.districts().get(id) {
                placed[d.kind.index()] += 1;
                completed += u32::from(d.completed && specialties.contains(d.kind.index()));
            }
        }
    }
    if completed < types {
        return BitMask64::EMPTY;
    }
    let average_q8 = completed * 256 / types;
    let mut result = BitMask64::EMPTY;
    for i in eligible.iter_ones() {
        // The reference truncates the difference to hundredths after
        // converting the average to fixed point.
        if average_q8.saturating_sub(placed[i] * 256) * 100 >= 256 {
            result.insert(i);
        }
    }
    result
}

pub(crate) fn refresh_all(rules: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId) {
    let Some(p) = w.state().players().get(owner) else {
        return;
    };
    let mask = discounts(rules, w.state(), p);
    if p.district_discounts != Some(mask)
        && let Some(mut player) = w.player_mut(owner)
    {
        player.set_district_discounts(Some(mask));
    }
}

pub(super) fn refresh_type(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: DistrictKind,
) {
    if !matches!(rules.district(kind).pricing, DistrictCost::UnderAverage(_)) {
        return;
    }
    let Some(p) = w.state().players().get(owner) else {
        return;
    };
    let Some(mut previous) = p.district_discounts else {
        return refresh_all(rules, w, owner);
    };
    let eligible = discounts(rules, w.state(), p).contains(kind.index());
    if eligible == previous.contains(kind.index()) {
        return;
    }
    if eligible {
        previous.insert(kind.index());
    } else {
        previous.remove(kind.index());
    }
    if let Some(mut player) = w.player_mut(owner) {
        player.set_district_discounts(Some(previous));
    }
}

pub(super) fn price(
    rules: &CompiledRules,
    state: &GameState,
    owner: PlayerId,
    kind: DistrictKind,
    plot: PlotId,
) -> i32 {
    if !rules.district(kind).repeatable
        && plot.index() < state.board().plot_count()
        && let Some(id) = state.board().district(plot)
        && let Some(d) = state.districts().get(id)
        && d.kind == kind
        && d.construction_cost > 0
    {
        return d.construction_cost;
    }
    let def = rules.district(kind);
    // The build queue checks the city's first district of this type before
    // asking the player for a fresh price, including for repeatable districts.
    if def.repeatable
        && plot.index() < state.board().plot_count()
        && let Some(city) = state
            .board()
            .city_owner(plot)
            .and_then(|id| state.cities().get(id))
        && city.owner == owner
        && let Some(first) = city
            .districts
            .iter()
            .filter_map(|&id| state.districts().get(id))
            .find(|d| d.kind == kind)
        && first.construction_cost > 0
    {
        return first.construction_cost;
    }
    current(rules, state, owner, kind)
}

/// District purchases quote the player price, independent of invested
/// production or a historical reservation price on a district site.
pub(super) fn current(
    rules: &CompiledRules,
    state: &GameState,
    owner: PlayerId,
    kind: DistrictKind,
) -> i32 {
    let def = rules.district(kind);
    let mut base = def.cost;
    match def.pricing {
        DistrictCost::Fixed => {
            return state
                .start_era()
                .opening()
                .district_cost(state.game_speed().adjust(base));
        }
        DistrictCost::UnderAverage(reduction)
            if state.players().get(owner).is_some_and(|p| {
                p.district_discounts
                    .unwrap_or_else(|| discounts(rules, state, p))
                    .contains(kind.index())
            }) =>
        {
            base = base * (100 - i32::from(reduction)) / 100
        }
        _ => {}
    }
    let progress = super::actions::progress_percent(rules, state, owner) as i32;
    state
        .start_era()
        .opening()
        .district_cost(state.game_speed().adjust(base + 9 * base * progress / 100))
}

/// Pillaging leaves floor(75% of cost) production already invested.
pub(super) fn repair(whole: i32) -> i32 {
    (whole - whole * 75 / 100) * 100
}
