//! XP2 samples each empire yield at its own step of activation.
use super::{diplomacy, economy, progression};
use crate::state::{GameState, GovernmentReview};
use c6_core::{CityId, PlayerId};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Live,
    /// Leave other players' diplomacy and tourism clocks alone.
    OwnerForecast,
}

pub(crate) struct Statement {
    pub unused_faith_q8: i64,
    pub gross: economy::IncomeQ8,
    pub tourism: progression::culture::Forecast,
    pub tax: economy::treasury::GoldBudget,
    pub net_precise: i64,
}

/// Sample each rate exactly when its component runs. A single pre-research
/// snapshot misses unlocks, disbands, anarchy recovery and obsolete policies.
pub(crate) fn opening_income(
    world: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    cities: &mut Vec<(CityId, economy::OpeningYields)>,
    scope: Scope,
) -> Statement {
    let statement = opening_before_faith(world, actor, cities, scope);
    credit_faith(world, actor, statement.gross.faith);
    statement
}

pub(super) fn credit_faith(world: &mut crate::WorldMut<'_>, actor: PlayerId, faith_q8: i64) {
    let mut p = world.player_mut(actor).unwrap();
    p.set_faith_precise(crate::state::income::balance_after(
        p.faith_precise(),
        faith_q8 * crate::state::income::TICK,
    ));
}

pub(super) fn opening_before_faith(
    world: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    cities: &mut Vec<(CityId, economy::OpeningYields)>,
    scope: Scope,
) -> Statement {
    let rules = world.rules();
    let budget = |state: &GameState, cities: &mut Vec<_>| {
        cities.clear();
        economy::treasury::budget(rules, state, actor, |cid, opening| {
            cities.push((cid, opening))
        })
    };

    let mut opening = budget(world.state(), cities);
    let science = opening.total.science;
    if progression::credit_science_q8(world, actor, opening.total.science).is_some() {
        opening = budget(world.state(), cities);
    }

    let tax = opening.gold;
    let sample = opening.sample();
    let net_precise = sample.net;
    if scope == Scope::Live {
        world.player_mut(actor).unwrap().set_treasury_income(sample);
    }
    let gold = opening.total.gold;
    if opening.gold.siphoned > 0 {
        economy::treasury::apply_siphon_losses(world, cities);
    }
    let p = world.state().players().get(actor).unwrap();
    // A repeated deficit can lose a Retainers garrison even when
    // the bankruptcy penalty itself stays in the same tier.
    let before_tax = (p.bankruptcy_amenities, p.units.len());
    economy::treasury::settle_precise(world, actor, net_precise, opening.unit_disc);

    let expired_deals = match scope {
        Scope::Live => diplomacy::deals::after_tax(world),
        Scope::OwnerForecast => diplomacy::deals::forecast_after_tax(world, actor),
    };

    if scope == Scope::Live {
        progression::culture::sample_domestic(world, actor);
    }
    // DoCulture resets the review target, but keeps the free change flag
    // from any earlier inspiration. Anarchy ends after taxation.
    world.player_mut(actor).unwrap().government_review = GovernmentReview::None;
    let restored = progression::government::restore(world, actor);
    let p = world.state().players().get(actor).unwrap();
    if expired_deals || restored || (p.bankruptcy_amenities, p.units.len()) != before_tax {
        opening = budget(world.state(), cities);
    }
    let first_era_turn = world.state().turn() == world.state().era_start_turn();
    let mut p = world.player_mut(actor).unwrap();
    if p.current_civic.is_none() || first_era_turn && p.ages.age != c6_rules::Age::Normal {
        p.policy_unlocked_this_turn = true;
    }
    let culture = opening.total.culture;
    let completed = progression::credit_culture_q8(world, actor, opening.total.culture);

    let tourism = match scope {
        Scope::Live => {
            progression::culture::settle_with_notices(world, actor);
            Default::default()
        }
        Scope::OwnerForecast => progression::culture::forecast(world, actor),
    };
    let expired = progression::expire_policies(world, actor);
    if expired || completed.is_some() {
        opening = budget(world.state(), cities);
    }
    Statement {
        unused_faith_q8: opening.unused_faith_q8,
        tourism,
        gross: economy::IncomeQ8 {
            science,
            gold,
            culture,
            faith: opening.total.faith,
        },
        tax,
        net_precise,
    }
}

/// Forecasts project pressure separately because hidden sources can invalidate a forecast.
/// Return extraction
/// at collection time for power dispatch following city turns.
pub(crate) fn activate_components(
    w: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    scope: Scope,
) -> [i32; 64] {
    match scope {
        Scope::Live => {
            progression::religion::settle_pressure(w, actor);
            progression::religion::update_forecasts(w);
            progression::religion::check_pantheon_notification(w, actor);
            progression::great_people::settle_great_people(w, actor);
            diplomacy::influence_income(w, actor);
        }
        Scope::OwnerForecast => progression::great_people::accrue(
            w,
            actor,
            progression::great_people::Settlement::Forecast,
        ),
    }
    // Player diplomacy runs after empire income. Only the
    // subsequent luxury allocation and city turns see the new
    // weariness penalties, including recovery after peace.
    diplomacy::weariness::settle(w, actor);
    if scope == Scope::Live {
        diplomacy::congress::report_points(w, actor);
    }
    crate::espionage::return_spies(w, actor);
    crate::climate::reset_consumption(w, actor);
    let extracted = economy::stockpile::collect(w, actor);
    progression::parks::settle(w, actor);
    if scope == Scope::Live {
        // Player::Units clears forfeited concealment during the fuel
        // pass, before governors and any individual city production.
        let count = w.state().players().get(actor).unwrap().units.len();
        for i in 0..count {
            let id = w.state().players().get(actor).unwrap().units[i];
            if w.state().unit_grants(id).concealment_forfeited {
                w.edit_unit_grants(id, |g| g.concealment_forfeited = false);
            }
        }
    }
    economy::power::military_upkeep(w, actor);
    // Governors establish after empire income and stockpiling,
    // in time for this activation's individual city turns.
    diplomacy::influence::advance(w, actor);
    // A conversion or quest may have changed patronage.
    if scope == Scope::Live {
        super::align_minors(w);
    }
    extracted
}
