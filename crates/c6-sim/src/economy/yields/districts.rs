//! Operating district yields before buildings and city-wide multipliers.
use super::*;
use c6_rules::DistrictRole::*;
use c6_state::District;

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
    ctx.plot = Some(district.plot);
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
    let pct = modifiers::sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::DistrictAdjacencyPercent,
        &ctx,
    );
    let raw = crate::economy::district_adjacency_yields(rules, state, d.kind, d.plot);
    let mut adj = raw.scale_percent(pct);
    // Collectivism changes the production adjacency modifier. It adds
    // to Craftsmen / Five-Year Plan before a coal plant reads GetYield.
    // Production mirrored from other yields and direct grants come later.
    if raw.production != 0 {
        adj.production += raw.production
            * modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::DistrictProductionYieldPercent,
                &ctx,
            )
            / 100;
    }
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
