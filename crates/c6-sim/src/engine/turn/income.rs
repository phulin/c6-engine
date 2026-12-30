//! XP2 samples each empire yield at its own step of activation.
use super::{diplomacy, economy, progression};
use crate::state::{GameState, GovernmentReview};
use c6_core::{CityId, PlayerId};

use crate::Activation;

/// Sample each rate exactly when its component runs. A single pre-research
/// snapshot misses unlocks, disbands, anarchy recovery and obsolete policies.
pub(crate) fn opening_income(
    world: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    cities: &mut Vec<(CityId, economy::OpeningYields)>,
    scope: Activation,
) -> Option<economy::power::OpeningSettlement> {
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
    if scope.is_live() {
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
        Activation::Live => diplomacy::deals::after_tax(world),
        Activation::Forecast { .. } => diplomacy::deals::forecast_after_tax(world, actor),
    };

    if scope.is_live() {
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
    let p = world.player_mut(actor).unwrap();
    if p.current_civic.is_none() || first_era_turn && p.ages.age != c6_rules::Age::Normal {
        p.policy_unlocked_this_turn = true;
    }
    let culture = opening.total.culture;
    let completed = progression::credit_culture_q8(world, actor, opening.total.culture);

    let tourism = match scope {
        Activation::Live => {
            progression::culture::settle_with_notices(world, actor);
            Default::default()
        }
        Activation::Forecast { .. } => progression::culture::forecast(world, actor),
    };
    let expired = progression::expire_policies(world, actor);
    if expired || completed.is_some() {
        opening = budget(world.state(), cities);
    }
    // Replay AI can take a free policy change at the civic unlock, before faith.
    #[cfg(feature = "native-replay")]
    if scope.is_live() && super::apply_opening_policies(world, actor) {
        opening.total.faith = economy::treasury::budget(rules, world.state(), actor, |_, _| {})
            .total
            .faith;
    }
    let p = world.player_mut(actor).unwrap();
    p.set_faith_precise(crate::state::income::balance_after(
        p.faith_precise(),
        opening.total.faith * crate::state::income::TICK,
    ));
    if scope.is_live() {
        return None;
    }
    Some(economy::power::OpeningSettlement {
        gold_precise: p.gold_precise(),
        faith_precise: p.faith_precise(),
        bankruptcy_amenities: p.bankruptcy_amenities,
        active_policies: p.active_policies.clone(),
        unused_faith_q8: opening.unused_faith_q8,
        tourism_credits: tourism.locations,
        international_tourism: tourism.international,
        income_q8: economy::IncomeQ8 {
            science,
            gold,
            culture,
            faith: opening.total.faith,
        },
        tax,
        net_gold_precise: net_precise,
    })
}

/// Hidden pressure sources and spy destinations invalidate a forecast.
/// Save extraction at collection time for power dispatch following city turns.
pub(crate) fn activate_components(
    w: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    scope: Activation,
) -> Option<[i32; 64]> {
    match scope {
        Activation::Live => {
            progression::religion::settle_pressure(w, actor);
            progression::religion::update_forecasts(w);
            progression::religion::check_pantheon_notification(w, actor);
            progression::great_people::settle_great_people(w, actor);
            diplomacy::influence_income(w, actor);
        }
        Activation::Forecast { state, .. } => {
            progression::religion::project_pressure(w, actor)?;
            // Espionage runs after treasury and before city production. A lost post
            // diverts even a future arrival immediately. Never check the actual
            // owner of a destination outside the player's current sight.
            let owner = state.players().get(actor)?;
            for &index in owner.off_map_spies() {
                let agent = owner.espionage.spies[usize::from(index)]?;
                if agent.escape.is_none()
                    && let Some(plot) = agent.return_plot
                    && !owner.visible.contains(plot.index())
                {
                    return None;
                }
            }

            progression::great_people::accrue(w, actor, scope)
        }
    }
    // Player diplomacy runs after empire income. Only the
    // subsequent luxury allocation and city turns see the new
    // weariness penalties, including recovery after peace.
    diplomacy::weariness::settle(w, actor);
    crate::espionage::return_spies(w, actor);
    crate::climate::reset_consumption(w, actor);
    let extracted = economy::stockpile::collect(w, actor);
    progression::parks::settle(w, actor);
    if scope.is_live() {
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
    if scope.is_live() {
        super::align_minors(w);
    }
    Some(extracted)
}
