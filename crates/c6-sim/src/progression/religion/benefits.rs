//! Apply the event-driven part of beliefs through the normal modifier sources.
use super::*;
use c6_core::BuildingKind;
use c6_rules::DistrictRole;
use c6_state::ProductionItem;

pub(super) fn player_bonus(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    ch: Channel,
) -> i32 {
    modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        ch,
        &EvalContext::for_player(actor),
    )
}

/// The empire vote precedes the new city's addition and may select
/// another player's religion. The enhancer belongs to that founder.
pub(crate) fn colonial_religion(
    rules: &CompiledRules,
    s: &GameState,
    owner: PlayerId,
) -> Option<ReligionId> {
    let rel = crate::progression::culture::majority_religion(s, s.players().get(owner)?)?;
    let founder = s.religions().get(rel)?.founder;
    modifiers::has_flag(
        rules,
        s,
        c6_rules::RuleFlag::ConvertNewCities,
        &EvalContext::for_player(founder),
    )
    .then_some(rel)
}

pub(crate) fn on_envoy(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    minor: PlayerId,
) {
    let pressure = player_bonus(rules, w.state(), actor, Channel::EnvoyPressure);
    if pressure <= 0 {
        return;
    }
    let Some(rel) = w.state().players().get(actor).and_then(|p| p.religion) else {
        return;
    };
    let city = w.state().players().get(minor).unwrap().capital;
    if w.state().cities().get(city).is_some() {
        change(rules, w, city, |c| c.add_religion_pressure(rel, pressure));
    }
}

/// Resolve changes in majority and first initiation separately. A takeover
/// can earn a historic moment even when this faith has led the city before.
pub(crate) fn change(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    edit: impl FnOnce(&mut c6_state::City),
) -> Option<ReligionId> {
    use crate::progression::ages::{Moment, record_with_rules};
    use c6_state::MomentKey;
    let previous = w.state().cities().get(city)?;
    let old_population = previous.population;
    let before = previous.majority_religion();
    let pending = before
        .filter(|&id| !previous.initiated(id))
        .map(|id| previous.followers(id));
    w.edit_city(city, edit);
    if w.state().cities().get(city)?.population != old_population {
        crate::economy::citizens::population_changed(rules, w, city, old_population);
        crate::progression::ages::settlement::growth(rules, w, city, old_population);
        crate::progression::boosts::population(rules, w, city);
    }
    if w.state().religions().is_empty() {
        return None;
    }
    let c = w.state().cities().get(city)?;
    if before != c.majority_religion() {
        crate::diplomacy::congress::emergency::hostile::conversion(w, city, before);
    }
    let c = w.state().cities().get(city)?;
    let religion = c.majority_religion()?;
    let owner = c.owner;
    let plot = c.plot;
    let first = !c.initiated(religion);
    if before == Some(religion) && (!first || pending == Some(c.followers(religion))) {
        return None;
    }
    let actor = w.state().religions().get(religion)?.founder;
    let kind = w.state().players().get(owner)?.kind;
    if before != Some(religion) {
        if kind == PlayerKind::CityState && w.state().players().get(owner)?.capital == city {
            crate::diplomacy::quests::for_minor(
                rules,
                w,
                actor,
                owner,
                c6_state::quests::Quest::ConvertCapital(religion),
            );
        }
        if let Some(b) = &rules.boosts
            && w.state()
                .cities()
                .iter()
                .filter(|(_, c)| c.majority_religion() == Some(religion))
                .nth(5)
                .is_some()
        {
            crate::progression::boost_civic(rules, w, actor, b.conversion);
        }
        if kind != PlayerKind::FreeCities
            && w.state().is_at_war(actor, owner)
            && w.remember_moment(actor, MomentKey::WartimeConversion(plot))
        {
            record_with_rules(rules, w, actor, Moment::WartimeConversion);
        }
        let history = w.state().history();
        let holy = history.iter().find_map(|&(_, key)| match key {
            MomentKey::ReligionFounded(other, p)
                if p == plot
                    && other != religion
                    && !history.contains(&(actor, MomentKey::HolyCityConversion(other))) =>
            {
                Some(other)
            }
            _ => None,
        });
        if let Some(other) = holy {
            w.remember_moment(actor, MomentKey::HolyCityConversion(other));
            record_with_rules(rules, w, actor, Moment::HolyCityConversion);
        }
    }
    if !first {
        return None;
    }
    w.edit_city(city, |c| {
        c.initiate_majority();
    });
    record_with_rules(rules, w, actor, Moment::Conversion);
    if kind == PlayerKind::CityState {
        let n = player_bonus(rules, w.state(), actor, Channel::ConversionEnvoys);
        for _ in 0..n {
            crate::diplomacy::give_free_envoy(rules, w, actor, owner);
        }
    }
    Some(religion)
}

pub fn building_cost(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    city: CityId,
    building: BuildingKind,
) -> Result<i64, &'static str> {
    let c = state.cities().get(city).ok_or("unknown city")?;
    if c.owner != actor {
        return Err("city not owned");
    }
    crate::economy::can_produce(rules, state, city, ProductionItem::Building(building))?;
    let b = rules.building(building);
    if matches!(
        rules.district(b.district).role,
        DistrictRole::Center | DistrictRole::Encampment
    ) && state.has_city_state_bonus(actor, c6_rules::CityState::Valletta)
    {
        // City::Gold uses the definition cost for purchases, even for
        // Flood Barriers, whose production cost depends on coastal tiles.
        let price = i64::from(b.cost) * if b.outer_defense_hp > 0 { 1 } else { 2 };
        return Ok((price - price % 5) * 100);
    }
    if !matches!(
        rules.district(b.district).role,
        DistrictRole::Campus | DistrictRole::TheaterSquare
    ) || !modifiers::has_flag(
        rules,
        state,
        c6_rules::RuleFlag::JesuitEducation,
        &EvalContext::for_city(actor, city),
    ) {
        return Err("faith purchase unavailable");
    }
    Ok(i64::from(b.cost) * 200)
}
