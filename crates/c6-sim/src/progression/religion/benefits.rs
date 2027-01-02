//! Apply the event-driven part of beliefs through the normal modifier sources.
use super::*;
use crate::diplomacy::intelligence::gossip;
use crate::state::ProductionItem;
use c6_core::BuildingKind;
use c6_rules::DistrictRole;

/// Religious Convert grants founder benefits without transferring
/// ownership of the religion or making its holy city a domestic one.
pub(crate) fn founder_faith(s: &GameState, p: &crate::state::Player) -> Option<ReligionId> {
    if p.leader == Some(c6_rules::Leader::Mvemba) && p.religion.is_none() {
        crate::progression::culture::majority_religion(s, p)
    } else {
        p.religion
    }
}

pub(crate) fn protected_religion(s: &GameState, city: &crate::state::City) -> Option<ReligionId> {
    s.players()
        .get(city.owner)
        .filter(|p| {
            city.inherited_religion.protected
                || p.has_established_promotion(city.id, c6_rules::GovernorPromotion::CitadelOfGod)
        })
        .and_then(|p| p.religion)
}

pub(crate) fn combat_pressure_allowed(
    s: &GameState,
    city: &crate::state::City,
    faith: ReligionId,
) -> bool {
    protected_religion(s, city).is_none_or(|own| own == faith)
}

pub(super) fn player_bonus(state: &GameState, actor: PlayerId, ch: Channel) -> i32 {
    Evaluation::for_player(state, actor).sum_i32(TargetKind::Player, ch)
}

/// The empire vote precedes the new city's addition and may select
/// another player's religion. The enhancer belongs to that founder.
pub(crate) fn colonial_religion(s: &GameState, owner: PlayerId) -> Option<ReligionId> {
    let rel = crate::progression::culture::majority_religion(s, s.players().get(owner)?)?;
    let founder = s.religions().get(rel)?.founder;
    Evaluation::for_player(s, founder)
        .has_flag(c6_rules::RuleFlag::ConvertNewCities)
        .then_some(rel)
}

/// Vatican City uses the same range and protection as a theological victory,
/// with no losing faith. Resolve the faith once, before converting any cities.
pub(crate) fn activated(w: &mut WorldMut<'_>, unit: UnitId) {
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
    nearby_pressure(w, plot, Some(faith), None, 400);
}

/// Combat and Vatican City use the same player and city traversal. The
/// responsible player applies only to the losing faith. Removal can initiate
/// another religion or satisfy a victory before any winning pressure arrives.
pub(crate) fn nearby_pressure(
    w: &mut WorldMut<'_>,
    plot: c6_core::PlotId,
    gain: Option<ReligionId>,
    loss: Option<(ReligionId, PlayerId)>,
    amount: i32,
) {
    if loss.is_none() && gain.is_none() {
        return;
    }
    let s = w.state();
    let cities = s
        .players()
        .iter()
        .flat_map(|(_, p)| p.cities_in_slot_order())
        .filter(|&id| {
            s.cities()
                .get(id)
                .is_some_and(|c| s.board().geometry().distance(plot, c.plot) <= 6)
        })
        .collect::<Vec<_>>();
    for id in cities {
        let s = w.state();
        let protected = protected_religion(s, s.cities().get(id).unwrap());
        if let Some((faith, actor)) = loss.filter(|&(faith, _)| Some(faith) != protected) {
            remove_pressure(w, id, Some(actor), faith, amount * 256);
        }
        if let Some(faith) = gain.filter(|&faith| Some(faith) == protected || protected.is_none()) {
            add_pressure(w, id, None, faith, amount.saturating_mul(256));
        }
    }
}

pub(crate) fn add_pressure(
    w: &mut WorldMut<'_>,
    city: CityId,
    actor: Option<PlayerId>,
    faith: ReligionId,
    amount: i32,
) {
    let Some(c) = w.cities().get(city) else {
        return;
    };
    let previous = Majority::of(c);
    w.add_city_pressure_q8(city, faith, amount);
    previous.spread(w, city, actor);
}

pub(crate) fn remove_pressure(
    w: &mut WorldMut<'_>,
    city: CityId,
    actor: Option<PlayerId>,
    faith: ReligionId,
    amount: i32,
) {
    let Some(c) = w.cities().get(city) else {
        return;
    };
    let previous = Majority::of(c);
    w.remove_city_pressure_q8(city, faith, amount);
    previous.spread(w, city, actor);
}

pub(crate) fn on_envoy(w: &mut WorldMut<'_>, actor: PlayerId, minor: PlayerId) {
    let pressure = player_bonus(w.state(), actor, Channel::EnvoyPressure);
    if pressure <= 0 {
        return;
    }
    let Some(rel) = w
        .state()
        .players()
        .get(actor)
        .and_then(|p| founder_faith(w.state(), p))
    else {
        return;
    };
    let city = w.state().players().get(minor).unwrap().capital;
    if w.state().cities().get(city).is_some() {
        add_pressure(w, city, Some(actor), rel, pressure.saturating_mul(256));
    }
}

/// CheckIfUnitFinished invokes ChangePopulation even when the amount is
/// zero. This can employ idle citizens before the city's food is read.
pub(crate) fn change_population(w: &mut WorldMut<'_>, city: CityId, population: u16) {
    let c = w.state().cities().get(city).unwrap();
    let old = c.population;
    let faith = Majority::of(c);
    if old != population {
        w.set_city_population(city, population);
    }
    population_signals(w, city, old, faith);
}

fn population_signals(
    w: &mut WorldMut<'_>,
    city: CityId,
    old: u16,
    faith: Majority,
) -> Option<ReligionId> {
    crate::economy::citizens::population_changed(w, city, old);
    let initiated = faith.changed(w, city);
    crate::progression::ages::settlement::growth(w, city, old);
    crate::progression::boosts::population(w, city);
    initiated
}

/// Transfers restore the copied faith only after buildings, population
/// and improvements. Ordinary growth recomputes it before size signals.
pub(crate) struct Majority(Option<ReligionId>, u16);

impl Majority {
    pub(crate) fn spread(self, w: &mut WorldMut<'_>, city: CityId, actor: Option<PlayerId>) {
        let before = (self.0, self.1);
        self.changed(w, city);
        if let Some(actor) = actor {
            crate::diplomacy::statements::active_spread(w, city, actor, before);
        }
    }
    pub(crate) fn of(city: &crate::state::City) -> Self {
        let faith = city.majority_religion();
        Self(faith, city.followers(faith.unwrap_or(ReligionId::NONE)))
    }

    pub(crate) fn changed(self, w: &mut WorldMut<'_>, city: CityId) -> Option<ReligionId> {
        let rules = w.rules();
        let Self(before, old_followers) = self;
        use crate::progression::ages::{Moment, record};
        use crate::state::MomentKey;
        let c = w.state().cities().get(city)?;
        let after = c.majority_religion();
        if before == after && old_followers == c.followers(after.unwrap_or(ReligionId::NONE)) {
            return None;
        }
        // XP2 also signals a change when only the leading follower count
        // changes. A conquest can change the new owner's empire majority
        // while the captured city keeps its religion.
        let owner = c.owner;
        let plot = c.plot;
        let first = after.is_some_and(|faith| !c.initiated(faith));
        // CityFollowsReligion compares GetID, including the slot and
        // serial but excluding the owner (Windows 61, turn 124).
        let players = w.state().players();
        let origin = players.get(owner)?;
        let restore: Vec<_> = players
            .iter()
            .filter_map(|(_, p)| {
                let id = p.city_with_same_local_id(origin, city)?;
                let c = w.state().cities().get(id)?;
                let previous = c.erased_follower_yields?;
                (c.majority_religion() != previous.into_option()).then_some(id)
            })
            .collect();
        for id in restore {
            w.set_erased_follower_yields(id, None);
        }
        let kind = w.state().players().get(owner)?.kind;
        // Religious Unity grants the token before the city-change signal,
        // including before a capital-conversion quest awards its own token.
        if kind == PlayerKind::CityState
            && first
            && let Some(faith) = after
        {
            let recipients: Vec<_> = w
                .state()
                .players()
                .iter()
                .filter(|(_, p)| p.alive && founder_faith(w.state(), p) == Some(faith))
                .map(|(actor, _)| actor)
                .collect();
            for actor in recipients {
                let n = player_bonus(w.state(), actor, Channel::ConversionEnvoys);
                for _ in 0..n {
                    crate::diplomacy::give_free_envoy(w, actor, owner);
                }
            }
        }
        gossip::majority(w, city);
        super::city_converted(w, owner);
        crate::diplomacy::opinion::city_religion(w, owner, before, after);
        if before != after {
            crate::diplomacy::congress::emergency::hostile::conversion(w, city, before);
        }
        let Some(religion) = after else {
            report_followers(w, city, None);
            return None;
        };
        let actor = w.state().religions().get(religion)?.founder;
        // Eras, History and Quests listen before Boost. Completing the Inspiration
        // can change policies or award further era score on this same signal.
        if first {
            record(w, actor, Moment::Conversion);
        }
        if before != Some(religion) {
            if kind != PlayerKind::FreeCities
                && w.state().is_at_war(actor, owner)
                && w.remember_moment(actor, MomentKey::WartimeConversion(plot))
            {
                record(w, actor, Moment::WartimeConversion);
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
                record(w, actor, Moment::HolyCityConversion);
            }
        }
        if kind == PlayerKind::CityState && w.state().players().get(owner)?.capital == city {
            crate::diplomacy::quests::for_minor(
                w,
                actor,
                owner,
                crate::state::quests::Quest::ConvertCapital(religion),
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
            crate::progression::boost_civic(w, actor, b.conversion);
        }
        report_followers(w, city, after);
        first.then_some(religion)
    }
}

/// Finish RecomputeFollowers after the city-change subscribers. Even
/// NO_RELIGION has an initiation bit.
pub(crate) fn report_followers(w: &mut WorldMut<'_>, city: CityId, majority: Option<ReligionId>) {
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let row = majority.unwrap_or(ReligionId::NONE);
    if !c.initiated(row) {
        w.set_city_initiated(city, row);
    }
}

pub fn building_cost(
    state: &GameState,
    actor: PlayerId,
    city: CityId,
    building: BuildingKind,
) -> Result<i64, &'static str> {
    let rules = state.rules();
    let c = state.cities().get(city).ok_or("unknown city")?;
    if c.owner != actor {
        return Err("city not owned");
    }
    crate::economy::can_produce(state, city, ProductionItem::Building(building))?;
    let b = rules.building(building);
    let ctx = Evaluation::for_city(state, city).producing(ProductionItem::Building(building));
    let role = rules.district(b.district).role;
    let mut discount = ctx.sum_i32(TargetKind::City, Channel::FaithPurchaseDiscount);
    if b.worship {
        // An invested worship building can outlive its enabling majority.
        // Gold::GetBuildingPurchaseCost checks that majority independently.
        if let Some(religion) = c
            .majority_religion()
            .and_then(|id| state.religions().get(id))
            && religion
                .worship
                .and_then(|id| rules.belief(id).worship_building)
                == Some(building)
        {
            discount += player_bonus(state, religion.founder, Channel::WorshipDiscount);
        }
    } else if matches!(role, DistrictRole::Center | DistrictRole::Encampment)
        && state.has_city_state_bonus(actor, c6_rules::CityState::Valletta)
    {
        if b.outer_defense_hp > 0 {
            discount += 50;
        }
    } else if !ctx.has_flag(c6_rules::RuleFlag::FaithBuilding) {
        return Err("faith purchase unavailable");
    }
    // Purchases use definition cost, even for variable-cost Flood Barriers.
    Ok(crate::economy::purchases::building_price(
        state, b.cost, false, discount,
    ))
}
