//! XP2 samples each empire yield at its own step of activation.
use super::{diplomacy, economy, progression};
use crate::state::{GameState, GovernmentReview, Phase, PlayerKind};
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

    progression::culture::settle_tourism(world, actor);
    let expired = progression::expire_policies(world, actor);
    if expired || completed.is_some() {
        opening = budget(world.state(), cities);
    }
    if can_review(world.state(), actor) {
        world.set_phase(Phase::PolicyReview { city: None });
        return;
    }
    settle_faith(world, actor, opening.total.faith);
}

fn can_review(s: &GameState, actor: PlayerId) -> bool {
    s.external_controller(actor)
        && s.phase() != Phase::Finished
        && s.players()
            .get(actor)
            .is_some_and(|p| p.kind == PlayerKind::Major && p.policy_unlocked_this_turn)
}

fn settle_faith(world: &mut crate::WorldMut<'_>, actor: PlayerId, faith: i64) {
    let p = world.player_mut(actor).unwrap();
    p.set_faith_precise(crate::state::income::balance_after(
        p.faith_precise(),
        faith * crate::state::income::TICK,
    ));
}

pub(super) fn activate(w: &mut crate::WorldMut<'_>, actor: PlayerId) {
    let mut roster = std::mem::take(&mut w.runtime_mut().scratch.opening);
    opening_income(w, actor, &mut roster);
    if !matches!(w.state().phase(), Phase::PolicyReview { .. }) {
        let extracted = components(w, actor);
        cities(w, actor, roster.drain(..).map(|(id, _)| id), extracted);
    }
    roster.clear();
    w.runtime_mut().scratch.opening = roster;
}

/// A snapshot may interrupt the turn at either free policy window.
/// The player owns the extraction rates and the city slot order.
pub(in crate::engine) fn resume(
    w: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    city: Option<CityId>,
) {
    w.set_phase(Phase::Decisions);
    let extracted = if let Some(id) = city {
        let output = economy::opening_yields(
            &mut crate::modifiers::YieldBatch::new(w.rules(), w.state()),
            id,
        );
        finish(w, id, output);
        let mut rates = [0; 64];
        for &(res, n) in &w.state().players().get(actor).unwrap().extracted_resources {
            rates[res.index()] = n;
        }
        rates
    } else {
        let faith = economy::treasury::budget(w.rules(), w.state(), actor, |_, _| {})
            .total
            .faith;
        settle_faith(w, actor, faith);
        components(w, actor)
    };
    let mut roster = w
        .state()
        .players()
        .get(actor)
        .unwrap()
        .cities_in_slot_order();
    if let Some(id) = city {
        roster.find(|&c| c == id);
    }
    cities(w, actor, roster.collect::<Vec<_>>().into_iter(), extracted);
}

fn components(w: &mut crate::WorldMut<'_>, actor: PlayerId) -> [i32; 64] {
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

    extracted
}

fn finish(w: &mut crate::WorldMut<'_>, city: CityId, output: economy::OpeningYields) {
    if let Some(target) = economy::finish_city(w, city, output) {
        w.rebellions().push((city, target));
    }
}

fn cities(
    w: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    roster: impl Iterator<Item = CityId>,
    extracted: [i32; 64],
) {
    for city in roster {
        let p = w.state().players().get(actor).unwrap();
        let before = (p.civics, p.policy_unlocked_this_turn);
        let opening = economy::opening_yields(
            &mut crate::modifiers::YieldBatch::new(w.rules(), w.state()),
            city,
        );
        let Some(mut step) = economy::settle_opening(w, city, opening) else {
            continue;
        };
        // Production and growth can unlock policies before loyalty.
        let p = w.state().players().get(actor).unwrap();
        if (before != (p.civics, p.policy_unlocked_this_turn) || step.completed.is_some())
            && can_review(w.state(), actor)
        {
            w.set_phase(Phase::PolicyReview { city: Some(city) });
            return;
        }
        if step.completed.is_some() {
            step.output = economy::opening_yields(
                &mut crate::modifiers::YieldBatch::new(w.rules(), w.state()),
                city,
            );
        }
        finish(w, city, step.output);
    }
    // All cities calculate loyalty before any change of ownership.
    for (city, target) in std::mem::take(w.rebellions()) {
        if let Some(new_owner) = crate::lifecycle::ownership::rebel(w, city, target) {
            w.observe(crate::Observation::CityRebelled {
                city,
                previous_owner: actor,
                new_owner,
            });
        }
    }
    economy::power::dispatch(w, actor, Some(extracted));
}
