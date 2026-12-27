//! Apply the event-driven part of beliefs through the normal modifier sources.
use super::*;
use crate::diplomacy::intelligence::gossip;
use c6_core::BuildingKind;
use c6_rules::DistrictRole;
use c6_state::ProductionItem;

pub(crate) fn protected_religion(s: &GameState, city: &c6_state::City) -> Option<ReligionId> {
    s.players()
        .get(city.owner)
        .filter(|p| p.has_established_promotion(city.id, c6_rules::GovernorPromotion::CitadelOfGod))
        .and_then(|p| p.religion)
}

pub(crate) fn combat_pressure_allowed(
    s: &GameState,
    city: &c6_state::City,
    faith: ReligionId,
) -> bool {
    protected_religion(s, city).is_none_or(|own| own == faith)
}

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

/// Vatican City uses the same range and protection as a theological victory,
/// with no losing faith. Resolve the faith once, before converting any cities.
pub(crate) fn activated(rules: &CompiledRules, w: &mut WorldMut<'_>, unit: UnitId) {
    let s = w.state();
    let Some(u) = s.units().get(unit) else {
        return;
    };
    if !s.has_city_state_bonus(u.owner, c6_rules::CityState::VaticanCity)
        || s.great_people().individual(unit).is_none()
    {
        return;
    }
    let plot = u.plot;
    let p = s.players().get(u.owner).unwrap();
    let Some(faith) = p
        .religion
        .or_else(|| crate::progression::culture::majority_religion(s, p))
    else {
        return;
    };
    for i in 0..s.players().slot_count() {
        let owner = PlayerId::new(i as u32);
        let Some(p) = w.state().players().get(owner) else {
            continue;
        };
        for j in 0..p.cities.len() {
            let s = w.state();
            let id = s.players().get(owner).unwrap().cities[j];
            let city = s.cities().get(id).unwrap();
            if s.board().geometry().distance(plot, city.plot) <= 6
                && combat_pressure_allowed(s, city, faith)
            {
                change(rules, w, id, |c| c.add_religion_pressure(faith, 400));
            }
        }
    }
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
    let old_followers = previous.followers(before.unwrap_or(ReligionId::NONE));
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
    let after = c.majority_religion();
    if before == after && old_followers == c.followers(after.unwrap_or(ReligionId::NONE)) {
        return None;
    }
    // XP2 also signals a change when only the leading follower count
    // changes. A conquest can change the new owner's empire majority
    // while the captured city keeps its religion.
    let owner = c.owner;
    if before != after {
        gossip::majority(w, city);
    }
    super::city_converted(w, owner);
    if before != after {
        crate::diplomacy::congress::emergency::hostile::conversion(w, city, before);
    }
    let c = w.state().cities().get(city)?;
    let religion = after?;
    let plot = c.plot;
    let first = !c.initiated(religion);
    if before == Some(religion) && !first {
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
    let ctx = EvalContext::for_city(actor, city);
    let role = rules.district(b.district).role;
    let mut discount = modifiers::sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::FaithPurchaseDiscount,
        &ctx,
    );
    if b.worship {
        // CanConstruct has already matched this building to the majority.
        // Its founder supplies the discount, even in someone else's city.
        let founder = c
            .majority_religion()
            .and_then(|id| state.religions().get(id))
            .ok_or("missing majority")?
            .founder;
        discount += player_bonus(rules, state, founder, Channel::WorshipDiscount);
    } else if matches!(role, DistrictRole::Center | DistrictRole::Encampment)
        && state.has_city_state_bonus(actor, c6_rules::CityState::Valletta)
    {
        if b.outer_defense_hp > 0 {
            discount += 50;
        }
    } else if !matches!(role, DistrictRole::Campus | DistrictRole::TheaterSquare)
        || !modifiers::has_flag(rules, state, c6_rules::RuleFlag::JesuitEducation, &ctx)
    {
        return Err("faith purchase unavailable");
    }
    // Purchases use definition cost, even for variable-cost Flood Barriers.
    Ok(crate::economy::purchases::building_price(
        state, b.cost, false, discount,
    ))
}
