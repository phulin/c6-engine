//! Operating district yields before buildings and city-wide multipliers.
use super::*;
use crate::state::District;
use c6_rules::DistrictRole::*;

/// Includes direct changes and adjacency mirrors. Placement previews use
/// raw adjacency alone, before the district exists.
pub fn district_output(state: &GameState, id: c6_core::DistrictId) -> Option<Yields> {
    let district = state.districts().get(id)?;
    let city = state.cities().get(district.city)?;
    if !district.completed || district.pillaged {
        return Some(Yields::ZERO);
    }
    let mut ctx = Evaluation::for_city(state, city.id);
    ctx.plot = Some(district.plot);
    Some(output(district, ctx).1)
}

/// Return the unmodified adjacency for building policy thresholds and the
/// district's full yield. A mirror reads its modified adjacency once, before
/// any flat yields or other mirrors are added.
pub(super) fn output(d: &District, ctx: Evaluation) -> (Yields, Yields) {
    let state = ctx.state();
    let rules = state.rules();
    let role = rules.district(d.kind).role;
    let (raw, mut adj) = adjacency(state, d, ctx);
    if role == HolySite && adj.faith > 0 {
        adj.food +=
            adj.faith * ctx.sum_i32(TargetKind::City, Channel::FaithAdjacencyFoodPercent) / 100;
        adj.production +=
            adj.faith * ctx.sum_i32(TargetKind::City, Channel::HolySiteProductionPercent) / 100;
    }
    if role == HolySite && state.great_people().holy_science == Some(d.id) {
        adj.science += adj.faith;
    }
    // Mirrored adjacency includes modifiers to the source yield.
    if matches!(role, CommercialHub | Harbor) && adj.gold > 0 {
        adj.science +=
            adj.gold / 100 * ctx.sum_i32(TargetKind::City, Channel::GoldAdjacencySciencePercent);
    }
    if role == Campus {
        adj.production += adj.science / 100
            * ctx.sum_i32(TargetKind::City, Channel::ScienceAdjacencyProductionPercent);
    }
    // Direct district yield changes are separate from mirrored and scaled adjacency.
    if d.kind == c6_core::DistrictKind::Mbanza {
        adj += Yields::whole(2, 0, 4, 0, 0, 0);
    }
    adj += ctx.sum_yields(TargetKind::City, Channel::DistrictYieldFlat);
    (raw, adj)
}

fn adjacency(state: &GameState, d: &District, ctx: Evaluation) -> (Yields, Yields) {
    let pct = ctx.sum_i32(TargetKind::City, Channel::DistrictAdjacencyPercent);
    let raw = crate::economy::district_adjacency_yields(state, d.kind, d.plot);
    let production_pct = if raw.production == 0 {
        0
    } else {
        ctx.sum_i32(TargetKind::City, Channel::DistrictProductionYieldPercent)
    };
    // Role bonuses affect only the specified yield, before mirrors.
    let role = state.rules().district(d.kind).role;
    let scale = |value: i32, applies: bool, extra: i32| {
        let percent = 100 + extra + if applies { pct } else { 0 };
        (i64::from(value) * i64::from(percent) / 10_000) as i32
    };
    let adj = Yields::whole(
        scale(raw.food, false, 0),
        scale(raw.production, role == IndustrialZone, production_pct),
        scale(raw.gold, matches!(role, CommercialHub | Harbor), 0),
        scale(raw.science, role == Campus, 0),
        scale(raw.culture, role == TheaterSquare, 0),
        scale(raw.faith, role == HolySite, 0),
    );
    (raw, adj)
}

/// GetAdjacencyYield includes multipliers but excludes mirrors and flat
/// grants. Sum the modifier on each yield before truncating separately.
pub(crate) fn adjacency_tourism(s: &GameState, d: &District, mut ctx: Evaluation) -> i32 {
    let r = s.rules();
    let copies = s
        .great_people()
        .adjacency_tourism
        .iter()
        .filter(|&&id| id == d.id)
        .count() as i32;
    let culture = r
        .district(d.kind)
        .adjacent_district_culture
        .is_some_and(|(_, tech)| {
            s.players()
                .get(ctx.owner())
                .is_some_and(|p| p.has_tech(tech))
        });
    if (copies == 0 && !culture) || !d.completed || d.pillaged {
        return 0;
    }
    ctx.plot = Some(d.plot);
    let (_, y) = adjacency(s, d, ctx);
    i32::from(culture) * (y.culture / 100)
        + (y.production / 100 + y.culture / 100 + y.science / 100) * copies
        + y.gold / 100 * copies / 2
        + y.faith / 100 * copies / 2
}
