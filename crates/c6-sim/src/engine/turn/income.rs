//! XP2 samples each empire yield at its own step of activation.
use super::{GameEvent, Simulator, diplomacy, economy, progression};
use c6_core::{CityId, PlayerId};
use c6_state::{GameState, GovernmentReview};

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
        let before = world.state().players().get(actor).unwrap().civics;
        if let Some(tech) =
            progression::credit_science_q8(&self.rules, &mut world, actor, opening.total.science)
        {
            events.push(GameEvent::TechCompleted {
                player: actor,
                tech,
            });
            // Research can also complete an inspiration before culture is sampled.
            let p = world.state().players().get(actor).unwrap();
            for i in p.civics.iter_ones().filter(|&i| !before.contains(i)) {
                events.push(GameEvent::CivicCompleted {
                    player: actor,
                    civic: self.rules.civics[i].kind,
                });
            }
            opening = budget(world.state(), cities);
        }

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
        let before = p.techs;
        let completed =
            progression::credit_culture_q8(&self.rules, &mut world, actor, opening.total.culture);
        if let Some(civic) = completed {
            events.push(GameEvent::CivicCompleted {
                player: actor,
                civic,
            });
            let p = world.state().players().get(actor).unwrap();
            for i in p.techs.iter_ones().filter(|&i| !before.contains(i)) {
                events.push(GameEvent::TechCompleted {
                    player: actor,
                    tech: self.rules.techs[i].kind,
                });
            }
        }
        progression::culture::settle_tourism(&self.rules, &mut world, actor);
        let expired = progression::expire_policies(&self.rules, &mut world, actor);
        if expired || completed.is_some() {
            opening = budget(world.state(), cities);
        }
        let mut p = world.player_mut(actor).unwrap();
        p.set_faith_precise(
            p.faith_precise()
                .saturating_add(opening.total.faith * c6_state::income::TICK),
        );
    }
}
