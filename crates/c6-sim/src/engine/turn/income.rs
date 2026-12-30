//! XP2 samples each empire yield at its own step of activation.
use super::{diplomacy, economy, progression};
use crate::state::{GameState, GovernmentReview};
use c6_core::{CityId, PlayerId};

/// Sample each rate exactly when its component runs. A single pre-research
/// snapshot misses unlocks, disbands, anarchy recovery and obsolete policies.
pub(crate) fn opening_income(
    world: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    cities: &mut Vec<(CityId, economy::OpeningYields)>,
) {
    let rules = world.rules();
    let budget = |state: &GameState, cities: &mut Vec<_>| {
        cities.clear();
        economy::treasury::budget(rules, state, actor, |cid, opening| {
            cities.push((cid, opening))
        })
    };

    let mut opening = budget(world.state(), cities);
    if progression::credit_science_q8(world, actor, opening.total.science).is_some() {
        opening = budget(world.state(), cities);
    }

    let sample = opening.sample();
    let net_precise = sample.net;
    world.player_mut(actor).unwrap().set_treasury_income(sample);
    if opening.gold.siphoned > 0 {
        economy::treasury::apply_siphon_losses(world, cities);
    }
    let p = world.state().players().get(actor).unwrap();
    // A repeated deficit can lose a Retainers garrison even when
    // the bankruptcy penalty itself stays in the same tier.
    let before_tax = (p.bankruptcy_amenities, p.units.len());
    economy::treasury::settle_precise(world, actor, net_precise, opening.unit_disc);

    let expired_deals = diplomacy::deals::after_tax(world);
    progression::culture::sample_domestic(world, actor);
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
    let completed = progression::credit_culture_q8(world, actor, opening.total.culture);

    progression::culture::settle_with_notices(world, actor);
    let expired = progression::expire_policies(world, actor);
    if expired || completed.is_some() {
        opening = budget(world.state(), cities);
    }
    // Replay AI can take a free policy change at the civic unlock, before faith.
    #[cfg(feature = "native-replay")]
    if super::apply_opening_policies(world, actor) {
        opening.total.faith = economy::treasury::budget(rules, world.state(), actor, |_, _| {})
            .total
            .faith;
    }
    let p = world.player_mut(actor).unwrap();
    p.set_faith_precise(crate::state::income::balance_after(
        p.faith_precise(),
        opening.total.faith * crate::state::income::TICK,
    ));
}

pub(super) fn activate(w: &mut crate::WorldMut<'_>, actor: PlayerId) {
    let mut roster = std::mem::take(&mut w.runtime_mut().scratch.opening);
    opening_income(w, actor, &mut roster);
    progression::religion::settle_pressure(w, actor);
    progression::religion::update_forecasts(w);
    progression::religion::check_pantheon_notification(w, actor);
    progression::great_people::settle_great_people(w, actor);
    diplomacy::influence_income(w, actor);
    // Player diplomacy runs after empire income. Only the
    // subsequent luxury allocation and city turns see the new
    // weariness penalties, including recovery after peace.
    diplomacy::weariness::settle(w, actor);
    crate::espionage::return_spies(w, actor);
    crate::climate::reset_consumption(w, actor);
    let extracted = economy::stockpile::collect(w, actor);
    progression::parks::settle(w, actor);
    // Player::Units clears forfeited concealment during the fuel
    // pass, before governors and any individual city production.
    let count = w.state().players().get(actor).unwrap().units.len();
    for i in 0..count {
        let id = w.state().players().get(actor).unwrap().units[i];
        if w.state().unit_grants(id).concealment_forfeited {
            w.edit_unit_grants(id, |g| g.concealment_forfeited = false);
        }
    }
    economy::power::military_upkeep(w, actor);
    // Governors establish after empire income and stockpiling,
    // in time for this activation's individual city turns.
    diplomacy::influence::advance(w, actor);
    // A conversion or quest may have changed patronage.
    super::align_minors(w);
    super::record_stats(w, actor);
    progression::activate_era(w, actor);
    crate::combat::air::opening(w, actor);

    // All cities calculate loyalty before any change of ownership.
    let mut rebellions = Vec::new();
    for (city, _) in roster.drain(..) {
        let opening = economy::opening_yields(
            &mut crate::modifiers::YieldBatch::new(w.rules(), w.state()),
            city,
        );
        let Some(mut step) = economy::settle_opening(w, city, opening) else {
            continue;
        };
        // Production and growth can unlock policies before loyalty.
        #[cfg(feature = "native-replay")]
        let changed = super::apply_opening_policies(w, actor);
        #[cfg(not(feature = "native-replay"))]
        let changed = false;
        if changed || step.completed.is_some() {
            step.output = economy::opening_yields(
                &mut crate::modifiers::YieldBatch::new(w.rules(), w.state()),
                city,
            );
        }
        if let Some(target) = economy::finish_city(w, city, step.output) {
            rebellions.push((city, target));
        }
    }
    w.runtime_mut().scratch.opening = roster;
    for (city, target) in rebellions {
        if let Some(new_owner) = crate::lifecycle::ownership::rebel(w, city, target) {
            w.observe(crate::Observation::CityRebelled {
                city,
                previous_owner: actor,
                new_owner,
            });
        }
    }
    economy::power::dispatch(w, actor, Some(extracted));
    economy::stockpile::check_notifications(w, actor);
    economy::trade::check_capacity_notification(w, actor);
}
