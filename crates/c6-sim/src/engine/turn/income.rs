//! XP2 samples each empire yield at its own step of activation.
use super::{GameEvent, Simulator, diplomacy, economy, progression};
use c6_core::{CityId, PlayerId};
use c6_state::{GameState, GovernmentReview};

/// Consume once at each settlement boundary. Nested grants can affect
/// either player, in an order that cannot be recovered from ownership masks.
pub(in crate::engine) fn report_progress(
    world: &mut c6_state::WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) {
    use c6_state::Delta;
    use c6_state::delta::ResearchCompletion;
    for delta in world.take_progress() {
        events.push(match delta {
            Delta::ResearchCompleted(ResearchCompletion::Technology { player, tech }) => {
                GameEvent::TechCompleted { player, tech }
            }
            Delta::ResearchCompleted(ResearchCompletion::Civic { player, civic }) => {
                GameEvent::CivicCompleted { player, civic }
            }
            Delta::EraScoreAwarded {
                player,
                points,
                total,
                dedication,
            } => GameEvent::EraScoreAwarded {
                player,
                points,
                total,
                dedication,
            },
            _ => unreachable!(),
        });
    }
}

impl Simulator {
    pub(super) fn opening_income(
        &mut self,
        actor: PlayerId,
        cities: &mut Vec<(CityId, economy::OpeningYields)>,
        events: &mut Vec<GameEvent>,
    ) {
        let budget = |state: &GameState, cities: &mut Vec<_>| {
            cities.clear();
            economy::treasury::budget(&self.rules, self.stock_ids, state, actor, |cid, opening| {
                cities.push((cid, opening))
            })
        };
        let mut world = self.state.world_mut(&mut self.deltas);
        let mut opening = budget(world.state(), cities);
        if progression::credit_science_q8(&self.rules, &mut world, actor, opening.total.science)
            .is_some()
        {
            opening = budget(world.state(), cities);
        }
        report_progress(&mut world, events);

        if opening.gold.siphoned > 0 {
            economy::treasury::apply_siphon_losses(&mut world, cities);
        }
        let p = world.state().players().get(actor).unwrap();
        // A repeated deficit can lose a Retainers garrison even when
        // the bankruptcy penalty itself stays in the same tier.
        let before_tax = (p.bankruptcy_amenities, p.units.len());
        economy::treasury::settle_precise(
            &self.rules,
            &mut world,
            actor,
            opening.net_precise(),
            opening.unit_disc,
            events,
        );

        let expired_deals = diplomacy::deals::after_tax(&self.rules, &mut world, events);

        // DoCulture resets the review target, but keeps the free change flag
        // from any earlier inspiration. Anarchy ends after taxation.
        world
            .player_mut(actor)
            .unwrap()
            .set_government_review(GovernmentReview::None);
        let restored = progression::government::restore(&self.rules, &mut world, actor);
        let p = world.state().players().get(actor).unwrap();
        if expired_deals || restored || (p.bankruptcy_amenities, p.units.len()) != before_tax {
            opening = budget(world.state(), cities);
        }
        let first_era_turn = world.state().turn() == world.state().era_start_turn();
        let mut p = world.player_mut(actor).unwrap();
        if p.current_civic.is_none() || first_era_turn && p.ages.age != c6_rules::Age::Normal {
            p.set_policy_unlocked_this_turn(true);
        }
        let completed =
            progression::credit_culture_q8(&self.rules, &mut world, actor, opening.total.culture);
        report_progress(&mut world, events);
        progression::culture::settle_tourism(&self.rules, &mut world, actor);
        let expired = progression::expire_policies(&self.rules, &mut world, actor);
        if expired || completed.is_some() {
            opening = budget(world.state(), cities);
        }
        let mut p = world.player_mut(actor).unwrap();
        p.set_faith_precise(c6_state::income::balance_after(
            p.faith_precise(),
            opening.total.faith * c6_state::income::TICK,
        ));
    }

    /// From passive religion through Governors::DoTurn. Return extraction
    /// at collection time for power dispatch following city turns.
    pub(super) fn activate_components(
        &mut self,
        actor: PlayerId,
        events: &mut Vec<GameEvent>,
    ) -> [i32; 64] {
        let mut sight_changed;
        let extracted = {
            let mut world = self.state.world_mut(&mut self.deltas);
            progression::religion::settle_pressure(&self.rules, &mut world, actor);
            progression::great_people::settle_great_people(
                &self.rules,
                self.stock_ids,
                &mut world,
                actor,
            );
            diplomacy::influence_income(&self.rules, &mut world, actor);
            // Player diplomacy runs after empire income. Only the
            // subsequent luxury allocation and city turns see the new
            // weariness penalties, including recovery after peace.
            diplomacy::weariness::settle(&mut world, actor);
            sight_changed = crate::espionage::return_spies(&self.rules, &mut world, actor, events);
            crate::climate::reset_consumption(&mut world, actor);
            let extracted = economy::stockpile::collect(&self.rules, &mut world, actor);
            economy::allocate_luxuries(&self.rules, &mut world, actor);
            // Player::Units clears forfeited concealment during the fuel
            // pass, before governors and any individual city production.
            let count = world.state().players().get(actor).unwrap().units.len();
            for i in 0..count {
                let id = world.state().players().get(actor).unwrap().units[i];
                if world.state().unit_grants(id).concealment_forfeited {
                    world.edit_unit_grants(id, |g| g.concealment_forfeited = false);
                    sight_changed = true;
                }
            }
            economy::power::military_upkeep(&self.rules, &mut world, actor);
            // Governors establish after empire income and stockpiling,
            // in time for this activation's individual city turns.
            if world
                .state()
                .players()
                .get(actor)
                .is_some_and(|p| p.governors.need_tick(&p.governor_assignments))
            {
                let influence = diplomacy::influence::Influence::ambassador(world.state(), actor);
                if world.advance_governors(actor)
                    && let Some(before) = influence
                {
                    sight_changed = true;
                    before.resolve(&self.rules, &mut world, actor);
                    diplomacy::war::align_minors(&self.rules, &mut world, events);
                    diplomacy::levy::settle_with_rules(&self.rules, &mut world);
                    // A new suzerain or Affluence can change imports
                    // immediately, after the normal resource allocation.
                    economy::reconcile_luxury_amenities(&self.rules, &mut world);
                }
            }
            extracted
        };
        if sight_changed {
            // Preserve what was seen on arrival even if a later operation
            // or city transfer removes the source this turn.
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            self.publish_sight();
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
        }
        extracted
    }
}
