use crate::diplomacy::influence::Influence;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::engine::{CommandError, Simulator};
use crate::{diplomacy, movement, progression};
use c6_core::{CityId, CivicKind, GovernmentKind, PlayerId, PolicyKind, TechKind};
use c6_rules::GovernorKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgressionOrder {
    ChooseDedication {
        dedication: c6_rules::Dedication,
    },
    PromoteGovernor {
        promotion: c6_rules::GovernorPromotion,
    },
    AssignGovernor {
        governor: GovernorKind,
        city: CityId,
    },
    ChooseTech {
        tech: TechKind,
    },
    ChooseCivic {
        civic: CivicKind,
    },
    SetGovernment {
        government: GovernmentKind,
    },
    UnlockPolicies,
    SetPolicies {
        policies: Vec<PolicyKind>,
    },
}

pub(in crate::engine) enum Plan {
    ChooseDedication(c6_rules::Dedication),
    PromoteGovernor {
        promotion: c6_rules::GovernorPromotion,
    },
    AssignGovernor {
        governor: GovernorKind,
        city: CityId,
    },
    ChooseTech(TechKind),
    ChooseCivic(CivicKind),
    SetGovernment(GovernmentKind),
    UnlockPolicies(i64),
    SetPolicies(Vec<PolicyKind>, i64),
}

impl Simulator {
    pub(in crate::engine) fn prepare_progression(
        &self,
        actor: PlayerId,
        command: &ProgressionOrder,
        player: &c6_state::Player,
    ) -> Result<Plan, CommandError> {
        match command {
            ProgressionOrder::ChooseDedication { dedication } => {
                if !progression::ages::available(player, self.state.world_era())
                    .any(|d| d == *dedication)
                {
                    return Err(CommandError::Rule("dedication unavailable".into()));
                }
                Ok(Plan::ChooseDedication(*dedication))
            }
            ProgressionOrder::PromoteGovernor { promotion } => {
                if !player.can_promote_governor(*promotion) {
                    return Err(CommandError::Rule("governor promotion unavailable".into()));
                }
                Ok(Plan::PromoteGovernor {
                    promotion: *promotion,
                })
            }
            ProgressionOrder::AssignGovernor { governor, city } => {
                diplomacy::loyalty::can_assign_governor(&self.state, actor, *governor, *city)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::AssignGovernor {
                    governor: *governor,
                    city: *city,
                })
            }
            ProgressionOrder::ChooseTech { tech } => {
                if !progression::can_research_tech(&self.rules, &self.state, actor, *tech) {
                    return Err(CommandError::Rule("tech unavailable".into()));
                }
                Ok(Plan::ChooseTech(*tech))
            }
            ProgressionOrder::ChooseCivic { civic } => {
                if !progression::can_research_civic(&self.rules, &self.state, actor, *civic) {
                    return Err(CommandError::Rule("civic unavailable".into()));
                }
                Ok(Plan::ChooseCivic(*civic))
            }
            ProgressionOrder::SetGovernment { government } => {
                progression::can_adopt_government(&self.rules, &self.state, actor, *government)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SetGovernment(*government))
            }
            ProgressionOrder::UnlockPolicies => {
                let price = progression::policy_unlock_cost(&self.rules, &self.state, actor);
                if price <= 0
                    || player.last_policy_change == Some(self.state.turn())
                    || player.gold < price
                    || player.government.is_none()
                {
                    return Err(CommandError::Rule("cannot purchase a policy unlock".into()));
                }
                Ok(Plan::UnlockPolicies(price))
            }
            ProgressionOrder::SetPolicies { policies } => {
                progression::validate_policies(&self.rules, &self.state, actor, policies)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                let player = self.state.players().get(actor).unwrap();
                let price = if player.active_policies == *policies {
                    0
                } else {
                    progression::policy_unlock_cost(&self.rules, &self.state, actor)
                };
                if price > 0 && player.gold < price {
                    return Err(CommandError::Rule(
                        "insufficient gold to unlock policies".into(),
                    ));
                }
                Ok(Plan::SetPolicies(policies.clone(), price))
            }
        }
    }

    pub(in crate::engine) fn apply_progression(&mut self, actor: PlayerId, plan: Plan) {
        match plan {
            Plan::ChooseDedication(d) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_age(actor, |p| {
                    p.dedications.insert(d as usize);
                    p.dedication_choices -= 1;
                });
                crate::traits::dedicated(&self.rules, &mut world, actor, d);
            }
            Plan::PromoteGovernor { promotion } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let before = Influence::ambassador(world.state(), actor);
                world.promote_governor(actor, promotion);
                if let Some(before) = before {
                    before.resolve(&self.rules, &mut world, actor);
                }
                progression::ages::record_with_rules(
                    &self.rules,
                    &mut world,
                    actor,
                    progression::ages::Moment::GovernorPromoted(promotion.governor()),
                );
            }
            Plan::AssignGovernor { governor, city } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let appointed = !world
                    .state()
                    .players()
                    .get(actor)
                    .unwrap()
                    .has_governor(governor);
                let previous = Influence::ambassador(world.state(), actor);
                let posting = Influence::posting(world.state(), city);
                diplomacy::loyalty::apply_assign_governor(&mut world, actor, governor, city);
                for before in previous.into_iter().chain(posting) {
                    before.resolve(&self.rules, &mut world, actor);
                }
                if appointed {
                    progression::ages::record_with_rules(
                        &self.rules,
                        &mut world,
                        actor,
                        progression::ages::Moment::GovernorAppointed,
                    );
                }
            }
            Plan::ChooseTech(tech) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(mut p) = world.player_mut(actor) {
                    p.set_current_tech(Some(tech));
                }
            }
            Plan::ChooseCivic(civic) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(mut p) = world.player_mut(actor) {
                    p.set_current_civic(Some(civic));
                }
            }
            Plan::UnlockPolicies(price) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let mut player = world.player_mut(actor).unwrap();
                *player.gold_mut() -= price;
                player.set_policy_unlocked_this_turn(true);
            }
            Plan::SetGovernment(gov) => {
                progression::government::adopt(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    actor,
                    gov,
                );
            }
            Plan::SetPolicies(policies, price) => {
                let turn = self.state.turn();
                let mut world = self.state.world_mut(&mut self.deltas);
                for &kind in &policies {
                    if !world
                        .state()
                        .players()
                        .get(actor)
                        .unwrap()
                        .active_policies
                        .contains(&kind)
                        && gossip::current(
                            &self.rules,
                            world.state(),
                            actor,
                            None,
                            self.rules.policy(kind).prereq_civic,
                        )
                    {
                        gossip::notify(&mut world, Gossip::Policy(kind), actor, None);
                    }
                }
                if let Some(mut p) = world.player_mut(actor) {
                    if p.active_policies != policies {
                        if price > 0 {
                            *p.gold_mut() -= price;
                            p.set_policy_unlocked_this_turn(true);
                        }
                        p.set_last_policy_change(Some(turn));
                        *p.active_policies_mut() = policies;
                    }
                }
                movement::borders::policies(&self.rules, &mut world, actor);
            }
        }
    }
}
