//! End-of-round healing. Religious units use a separate health modifier
//! group and never inherit ordinary unit auras or territory base rates.
use crate::economy;
use crate::modifiers::{self, Evaluation};
use crate::movement::borders::{Territory, territory};
use crate::state::{GameState, Unit};
use c6_core::{EntityId, PlotId};
use c6_rules::{Channel, DistrictRole, Domain, GovernorPromotion, TargetKind};

/// Formation::ChangeMovesRemaining and combat sample the ability as
/// the action resolves. A promotion later in the turn cannot undo it.
pub(crate) fn after_action(s: &GameState, u: &Unit) -> bool {
    modifiers::has_ability(s, u, c6_rules::RuleFlag::HealAfterAction)
}

/// Unit::Manager::RestoreMovement also resets healing after a mid-turn grant.
pub(crate) fn on_restore(s: &GameState, u: &Unit) -> bool {
    s.players()
        .get(u.owner)
        .is_some_and(|p| p.kind != crate::state::PlayerKind::Barbarian)
        && (s.flight(u.id).is_none_or(|f| f.patrol.is_none()) || after_action(s, u))
}

/// Health restored at the current position if no more orders or changes
/// to territory, support, fallout or resources intervene this round.
pub fn recovery(state: &crate::state::GameState, u: &Unit) -> i16 {
    if !u.eligible_to_heal
        || u.hp <= 0
        || u.hp >= Unit::MAX_HP
        || state
            .players()
            .get(u.owner)
            .is_none_or(|p| p.kind == crate::state::PlayerKind::Barbarian)
        || (state.has_fallout() && state.fallout(u.plot) > 0)
        || !resource_available(state, u)
    {
        return 0;
    }
    rate(state, u).clamp(0, Unit::MAX_HP - u.hp)
}

fn nearby(s: &GameState, plot: PlotId) -> impl Iterator<Item = PlotId> {
    s.board()
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
        .chain(std::iter::once(plot))
}

/// XP2 uses the same district Faith (including intact buildings) for
/// religious defense and for the owner's healing rate.
pub(crate) fn holy_site_faith(
    s: &GameState,
    district: &crate::state::District,
    city: &crate::state::City,
) -> i32 {
    let r = s.rules();
    let plot = district.plot;
    // GetYieldIncludingBuildings starts with the operating district's
    // complete output, including direct changes outside adjacency.
    let mut faith = economy::yields::district_output(s, district.id).map_or(0, |y| y.faith);
    for i in city.buildings.iter_ones() {
        let building = &r.buildings[i];
        if !city.pillaged_buildings.contains(i)
            && city.building_plot(building.kind).map_or_else(
                || r.district(building.district).role == DistrictRole::HolySite,
                |site| site == plot,
            )
        {
            faith += building.yields.faith;
        }
    }
    faith / 100
}

fn religious(s: &GameState, u: &Unit) -> i16 {
    let r = s.rules();
    let mut aura = 0;
    let best = nearby(s, u.plot)
        .filter_map(|plot| {
            let district = s.districts().get(s.board().district(plot)?)?;
            let city = s.cities().get(district.city)?;
            if !district.completed || r.district(district.kind).role != DistrictRole::HolySite {
                return None;
            }
            let mut ctx = Evaluation::for_city(s, district.city);
            ctx.plot = Some(plot);
            // Holy Waters attaches to each eligible Holy Site and affects all
            // religious units nearby. The district base rate only helps its owner.
            aura += ctx.sum_i32(TargetKind::City, Channel::Healing);
            if city.owner != u.owner {
                return None;
            }
            let faith = holy_site_faith(s, district, city);
            Some((3 * faith) as i16)
        })
        .max()
        .unwrap_or_default();
    let b = s.board();
    let improvement = b
        .improvement(u.plot)
        .filter(|_| b.owner(u.plot) == Some(u.owner) && !b.is_improvement_pillaged(u.plot))
        .map_or(0, |kind| r.improvement(kind).religious_healing);
    best.max(improvement).saturating_add(aura as i16)
}

/// Strategic healing needs an unreserved copy even if upkeep is zero.
pub(crate) fn resource_available(s: &GameState, u: &Unit) -> bool {
    let r = s.rules();
    let Some(resource) = r.unit(u.kind).prereq_resource else {
        return true;
    };
    s.players().get(u.owner).is_some_and(|player| {
        !matches!(
            player.kind,
            crate::state::PlayerKind::Major | crate::state::PlayerKind::FreeCities
        ) || economy::stockpile::available(player, resource) >= 1
    })
}

pub(crate) fn rate(state: &crate::state::GameState, u: &Unit) -> i16 {
    let r = state.rules();

    let ground = territory(state, u.owner, u.plot);
    if crate::movement::orders::healing_blocked(state, u) {
        return 0;
    }
    let def = r.unit(u.kind);
    let b = state.board();
    if def.domain != Domain::Sea
        && b.owner(u.plot) == Some(u.owner)
        && let Some(city) = b.city_owner(u.plot)
        && (state
            .players()
            .get(u.owner)
            .is_some_and(|p| p.has_established_promotion(city, GovernorPromotion::LayingOnOfHands))
            || (def.religious_strength > 0
                && state
                    .cities()
                    .get(city)
                    .is_some_and(|c| c.inherited_religion.full_heal)))
    {
        return Unit::MAX_HP;
    }
    if def.religious_strength > 0 {
        return religious(state, u);
    }
    let base: i16 = match (def.domain, ground) {
        (Domain::Sea, Territory::Friendly) => {
            // A functioning Cothon grants the player one bonus. The
            // receiving city only needs a completed Cothon, even pillaged
            // (Districts::HasDistrict, Windows 74, 1793532).
            let bonus =
                b.city_owner(u.plot)
                    .filter(|_| b.owner(u.plot) == Some(u.owner))
                    .and_then(|id| state.cities().get(id))
                    .filter(|city| {
                        city.districts.iter().any(|&id| {
                            state.districts().get(id).is_some_and(|d| {
                                d.completed && d.kind == c6_core::DistrictKind::Cothon
                            })
                        })
                    })
                    .and_then(|_| state.players().get(u.owner))
                    .and_then(|p| {
                        p.cities
                            .iter()
                            .map(|&id| {
                                Evaluation::for_city(state, id)
                                    .sum_i32(TargetKind::City, Channel::FriendlyNavalHealing)
                            })
                            .find(|&n| n != 0)
                    })
                    .unwrap_or(0);
            20 + bonus as i16
        }
        (Domain::Sea, Territory::Neutral) => {
            modifiers::unit_bonus(state, u, Channel::NeutralHealing) as i16
        }
        (Domain::Sea, Territory::Enemy) => {
            modifiers::unit_bonus(state, u, Channel::EnemyHealing) as i16
        }
        (_, Territory::Friendly) => {
            if state.city_at_plot(u.plot).is_some() {
                20
            } else {
                15
            }
        }
        _ if u.embarked => return 0,
        (_, Territory::Neutral) => 10,
        (_, Territory::Enemy) => 5,
    };
    let mut heal = base
        .saturating_add(state.congress().emergency_healing(u.owner, b.owner(u.plot)))
        .saturating_add(crate::progression::great_people::actions::healing(state, u))
        .saturating_add(modifiers::unit_bonus(state, u, Channel::Healing) as i16);
    let mut landmark = 0;
    for plot in nearby(state, u.plot) {
        if plot != u.plot
            && def.domain == Domain::Land
            && let Some(site) = b.landmark(plot)
        {
            landmark = landmark.max(site.healing);
        }
        for source in state
            .units_at(plot)
            .filter_map(|id| state.units().get(id))
            .filter(|source| source.owner == u.owner)
        {
            heal = heal
                .saturating_add(modifiers::unit_bonus(state, source, Channel::HealingAura) as i16);
        }
    }
    heal.saturating_add(i16::from(landmark))
}
