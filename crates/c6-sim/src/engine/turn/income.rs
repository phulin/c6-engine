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
    let budget = |state: &GameState, cities: &mut Vec<_>| {
        cities.clear();
        economy::treasury::budget(state, actor, |cid, opening| cities.push((cid, opening)))
    };

    let mut opening = budget(world.state(), cities);
    if progression::credit_science_q8(world, actor, opening.total.science).is_some() {
        opening = budget(world.state(), cities);
    }

    let sample = opening.sample();
    let net_precise = sample.net;
    world.set_treasury_income(actor, sample);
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
    world.set_government_review(actor, GovernmentReview::None);
    let restored = progression::government::restore(world, actor);
    let p = world.state().players().get(actor).unwrap();
    if expired_deals || restored || (p.bankruptcy_amenities, p.units.len()) != before_tax {
        opening = budget(world.state(), cities);
    }
    let first_era_turn = world.state().turn() == world.state().era_start_turn();
    let should_unlock = world.state().players().get(actor).is_some_and(|p| {
        p.current_civic.is_none() || first_era_turn && p.ages.age != c6_rules::Age::Normal
    });
    if should_unlock {
        world.set_policy_unlocked_this_turn(actor, true);
    }
    let completed = progression::credit_culture_q8(world, actor, opening.total.culture);

    progression::culture::settle_tourism(world, actor);
    let expired = progression::expire_policies(world, actor);
    if expired || completed.is_some() {
        opening = budget(world.state(), cities);
    }
    let faith_before = world.state().players().get(actor).unwrap().faith_precise();
    world.set_faith_precise(
        actor,
        crate::state::income::balance_after(
            faith_before,
            opening.total.faith * crate::state::income::TICK,
        ),
    );
}

fn empire(w: &mut crate::WorldMut<'_>, actor: PlayerId) -> [i32; 64] {
    let mut roster = std::mem::take(&mut w.runtime_mut().scratch.opening);
    opening_income(w, actor, &mut roster);
    roster.clear();
    w.runtime_mut().scratch.opening = roster;
    progression::religion::settle_pressure(w, actor);
    progression::religion::update_forecasts(w);
    progression::religion::check_pantheon_notification(w, actor);
    progression::great_people::settle_great_people(w, actor);
    diplomacy::influence_income(w, actor);
    // Player diplomacy runs after empire income. Only the
    // subsequent luxury allocation and city turns see the new
    // weariness penalties, including recovery after peace.
    diplomacy::weariness::settle(w, actor);
    diplomacy::statements::settle(w, actor);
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
            w.set_unit_concealment_forfeited(id, false);
        }
    }
    economy::power::military_upkeep(w, actor);
    // Governors establish after empire income and stockpiling,
    // in time for this activation's individual city turns.
    diplomacy::influence::advance(w, actor);
    // A conversion or quest may have changed patronage.
    super::align_minors(w);
    super::record_stats(w, actor);
    extracted
}

pub(super) fn activate(w: &mut crate::WorldMut<'_>, actor: PlayerId) {
    let barbarian = w.players().get(actor).unwrap().kind == crate::state::PlayerKind::Barbarian;
    let extracted = (!barbarian).then(|| empire(w, actor));
    // Every seat samples its era and handles placement before its city pass.
    // Barbarians adopt shared research later, during controller activation.
    progression::activate_era(w, actor);
    crate::combat::air::opening(w, actor);

    // All cities calculate loyalty before any change of ownership.
    let mut rebellions = Vec::new();
    let mut cursor = 0;
    while let Some(city) = w.players().get(actor).unwrap().next_city(&mut cursor) {
        let opening = economy::opening_yields(w.state(), city);
        let Some(mut step) = economy::settle_opening(w, city, opening) else {
            continue;
        };
        if step.completed.is_some() {
            step.output = economy::opening_yields(w.state(), city);
        }
        if economy::finish_city(w, city, step.output).is_some() {
            rebellions.push(city);
        }
    }
    for city in rebellions {
        if let Some(c) = w.cities().get(city)
            && c.owner == actor
            && let Some(target) = c.identity.transfer
        {
            crate::lifecycle::ownership::rebel(w, city, target);
        }
    }
    if let Some(extracted) = extracted {
        economy::power::dispatch(w, actor, Some(extracted));
    }
}
