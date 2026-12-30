//! Operating district yields before buildings and city-wide multipliers.
use super::*;
use c6_rules::DistrictRole::*;
use crate::state::District;

/// Includes direct changes and adjacency mirrors. Placement previews use
/// raw adjacency alone, before the district exists.
pub fn district_output(
    rules: &CompiledRules,
    state: &GameState,
    id: c6_core::DistrictId,
) -> Option<Yields> {
    let district = state.districts().get(id)?;
    let city = state.cities().get(district.city)?;
    if !district.completed || district.pillaged {
        return Some(Yields::ZERO);
    }
    let mut ctx = EvalContext::for_city(city.owner, city.id);
    ctx.plot.id = Some(district.plot);
    Some(output(&mut modifiers::YieldBatch::new(rules, state), district, ctx).1)
}

/// Return the unmodified adjacency for building policy thresholds and the
/// district's full yield. A mirror reads its modified adjacency once, before
/// any flat yields or other mirrors are added.
pub(super) fn output(
    batch: &mut modifiers::YieldBatch<'_>,
    d: &District,
    ctx: EvalContext,
) -> (Yields, Yields) {
    let (rules, state) = batch.snapshot();
    let role = rules.district(d.kind).role;
    let (raw, mut adj) = adjacency(rules, state, d, ctx);
    if role == HolySite && adj.faith > 0 {
        adj.food += adj.faith
            * modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::FaithAdjacencyFoodPercent,
                &ctx,
            )
            / 100;
        adj.production += adj.faith
            * modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::HolySiteProductionPercent,
                &ctx,
            )
            / 100;
    }
    if role == HolySite && state.great_people().holy_science == Some(d.id) {
        adj.science += adj.faith;
    }
    // Mirrored adjacency includes modifiers to the source yield.
    if matches!(role, CommercialHub | Harbor) && adj.gold > 0 {
        adj.science += adj.gold / 100
            * modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::GoldAdjacencySciencePercent,
                &ctx,
            );
    }
    if role == Campus && adj.science > 0 {
        adj.production += adj.science / 100
            * modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::ScienceAdjacencyProductionPercent,
                &ctx,
            );
    }
    // Direct district yield changes are separate from mirrored and scaled adjacency.
    adj += batch.sum(TargetKind::City, Channel::DistrictYieldFlat, &ctx);
    (raw, adj)
}

fn adjacency(
    rules: &CompiledRules,
    state: &GameState,
    d: &District,
    ctx: EvalContext,
) -> (Yields, Yields) {
    let pct = modifiers::sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::DistrictAdjacencyPercent,
        &ctx,
    );
    let raw = crate::economy::district_adjacency_yields(rules, state, d.kind, d.plot);
    let production_pct = if raw.production == 0 {
        0
    } else {
        modifiers::sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::DistrictProductionYieldPercent,
            &ctx,
        )
    };
    // District::GetAdjacencyYield returns whole units. Combine modifiers
    // before truncating each yield, before mirrors and city percentages.
    let scale =
        |value: i32, extra: i32| (i64::from(value) * i64::from(100 + pct + extra) / 10_000) as i32;
    let adj = Yields::whole(
        scale(raw.food, 0),
        scale(raw.production, production_pct),
        scale(raw.gold, 0),
        scale(raw.science, 0),
        scale(raw.culture, 0),
        scale(raw.faith, 0),
    );
    (raw, adj)
}

/// GetAdjacencyYield includes multipliers but excludes mirrors and flat
/// grants. Sum the modifier on each yield before truncating separately.
pub(crate) fn adjacency_tourism(
    r: &CompiledRules,
    s: &GameState,
    d: &District,
    mut ctx: EvalContext,
) -> i32 {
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
                .get(ctx.player)
                .is_some_and(|p| p.has_tech(tech))
        });
    if (copies == 0 && !culture) || !d.completed || d.pillaged {
        return 0;
    }
    ctx.plot.id = Some(d.plot);
    let (_, y) = adjacency(r, s, d, ctx);
    i32::from(culture) * (y.culture / 100)
        + (y.production / 100 + y.culture / 100 + y.science / 100) * copies
        + y.gold / 100 * copies / 2
        + y.faith / 100 * copies / 2
}
