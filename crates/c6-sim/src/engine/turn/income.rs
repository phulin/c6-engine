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
        let amenities = p.bankruptcy_amenities;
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
        if expired_deals
            || restored
            || world
                .state()
                .players()
                .get(actor)
                .unwrap()
                .bankruptcy_amenities
                != amenities
        {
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
}
