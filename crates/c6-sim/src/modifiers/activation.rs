use super::*;

/// The stock Muscat and Mitla grants each attach one CityHasDistrict
/// requirement to the cities of every recipient.
pub(crate) fn district_bonus(
    m: &CompiledModifier,
) -> Option<(c6_core::DistrictKind, c6_rules::CityState)> {
    if m.source != ModifierSource::Global {
        return None;
    }
    let Predicate::All(parts) = &m.def.predicate else {
        return None;
    };
    match parts.as_slice() {
        [
            Predicate::HasDistrict(k),
            Predicate::ReceivesCityStateBonus(minor),
        ] => Some((*k, *minor)),
        _ => None,
    }
}

#[inline]
pub(crate) fn active(
    rules: &CompiledRules,
    state: &GameState,
    ctx: &EvalContext,
    m: &CompiledModifier,
) -> bool {
    let active = match m.source {
        // Warrior Monks attaches its Holy Site trigger to the founder. The
        // unit purchase remains local to cities following that religion.
        ModifierSource::Belief(id, c6_rules::BeliefKind::Follower)
            if m.def.target == TargetKind::Player =>
        {
            state
                .players()
                .get(ctx.player)
                .and_then(|p| p.religion)
                .and_then(|rid| state.religions().get(rid))
                .is_some_and(|r| r.follower_belief == id)
        }
        ModifierSource::Building(_) if m.def.target == TargetKind::Plot => plots::source(
            state,
            ctx,
            ctx.plot.id.and_then(|p| state.board().city_owner(p)),
            m.source,
        ),
        ModifierSource::Building(kind) if m.def.target == TargetKind::Player => {
            state.players().get(ctx.player).is_some_and(|p| {
                p.cities.iter().any(|&id| {
                    state
                        .cities()
                        .get(id)
                        .is_some_and(|c| c.has_operating_building(kind))
                })
            })
        }
        _ => source_is_active(state, ctx, m.source),
    };
    if !active {
        return false;
    }
    if m.def.channel == Channel::CityPower
        && m.def.predicate
            == Predicate::EstablishedPromotion(c6_rules::GovernorPromotion::RenewableEnergy)
        && let ModifierSource::Building(k) = m.source
        && ctx.city.get(state).is_some_and(|c| {
            c.pending_renewables
                .contains(&crate::state::governors::RenewableSource::Building(k))
        })
    {
        return false;
    }
    if matches!(m.def.channel, Channel::Amenities | Channel::GrowthPercent)
        && let Some(city) = ctx.city.id
        && let Some((_, minor)) = district_bonus(m)
        && state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.retained_district_bonuses().contains(&(city, minor)))
    {
        return predicate_matches(rules, state, ctx, &Predicate::ReceivesCityStateBonus(minor));
    }
    if let Predicate::SpecialtyDistricts(n) = m.def.predicate
        && let Some(city) = ctx.city.id
        && state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.retained_specialty_requirement(city, m.source, n))
    {
        return true;
    }
    if m.def.channel == Channel::BuildingYieldPercent
        && let ModifierSource::Policy(card) = m.source
        && let Some(city) = ctx.city.id
        && let Some(adjacency) = state
            .players()
            .get(ctx.player)
            .and_then(|p| p.policy_adjacency(city, card))
    {
        return predicate_matches(
            rules,
            state,
            &EvalContext {
                city: CityContext {
                    adjacency,
                    ..ctx.city
                },
                ..*ctx
            },
            &m.def.predicate,
        );
    }
    predicate_matches(rules, state, ctx, &m.def.predicate)
}
