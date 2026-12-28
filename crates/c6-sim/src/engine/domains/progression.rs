mod queue;
use crate::diplomacy::influence::Influence;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::engine::{CommandError, Simulator};
use crate::progression::government::{self, Loadout};
use crate::{diplomacy, movement, progression};
use c6_core::{CityId, CivicKind, GovernmentKind, PlayerId, PolicyKind, TechKind};
use c6_rules::GovernorKind;
pub use queue::{ResearchMode, ResearchSelection};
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
    /// Complete loadout. Omitted positions are cleared before new cards are placed.
    SetPolicySlots {
        placements: Vec<c6_state::PolicyPlacement>,
    },
    /// Acknowledge the opportunity without changing government.
    ConsiderGovernment,
    /// Spend a title without selecting a post. AssignGovernor can also do both.
    AppointGovernor {
        governor: GovernorKind,
    },
    QueueTech {
        selection: ResearchSelection<TechKind>,
        mode: ResearchMode,
    },
    QueueCivic {
        selection: ResearchSelection<CivicKind>,
        mode: ResearchMode,
    },
    /// Clear occupied slots, then fill empty slots in the supplied order.
    /// A card may return to its original position in the same command.
    EditPolicySlots {
        clear: Vec<c6_state::PolicyPosition>,
        add: Vec<c6_state::PolicyPlacement>,
    },
}

pub(in crate::engine) enum Plan {
    ChooseDedication(c6_rules::Dedication),
    AppointGovernor(GovernorKind),
    PromoteGovernor {
        promotion: c6_rules::GovernorPromotion,
    },
    AssignGovernor {
        governor: GovernorKind,
        city: CityId,
    },
    QueueTech(queue::Edit<TechKind>),
    QueueCivic(queue::Edit<CivicKind>),
    SetGovernment(GovernmentKind),
    UnlockPolicies(i64),
    SetPolicies(government::PolicyChange),
    ConsiderGovernment,
    Unchanged,
}

impl Simulator {
    fn appoint_governor(&mut self, actor: PlayerId, governor: GovernorKind) {
        let mut world = self.state.world_mut(&mut self.deltas);
        world.appoint_governor(actor, governor);
        progression::ages::record_with_rules(
            &self.rules,
            &mut world,
            actor,
            progression::ages::Moment::GovernorAppointed,
        );
    }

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
            ProgressionOrder::AppointGovernor { governor } => {
                if !player.can_appoint_governor(*governor) {
                    return Err(CommandError::Rule(
                        "governor appointment unavailable".into(),
                    ));
                }
                Ok(Plan::AppointGovernor(*governor))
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
            ProgressionOrder::ChooseTech { tech } => Ok(self
                .tech_edit(
                    player,
                    &ResearchSelection::Single(*tech),
                    ResearchMode::Exclusive,
                )?
                .map_or(Plan::Unchanged, Plan::QueueTech)),
            ProgressionOrder::QueueTech { selection, mode } => Ok(self
                .tech_edit(player, selection, *mode)?
                .map_or(Plan::Unchanged, Plan::QueueTech)),
            ProgressionOrder::ChooseCivic { civic } => Ok(self
                .civic_edit(
                    player,
                    &ResearchSelection::Single(*civic),
                    ResearchMode::Exclusive,
                )?
                .map_or(Plan::Unchanged, Plan::QueueCivic)),
            ProgressionOrder::QueueCivic { selection, mode } => Ok(self
                .civic_edit(player, selection, *mode)?
                .map_or(Plan::Unchanged, Plan::QueueCivic)),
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
            ProgressionOrder::ConsiderGovernment => {
                if !government::needs_review(&self.state, player) {
                    return Err(CommandError::Rule("no pending government review".into()));
                }
                Ok(Plan::ConsiderGovernment)
            }
            ProgressionOrder::SetPolicies { policies } => {
                self.plan_policies(player, Loadout::Auto(policies))
            }
            ProgressionOrder::EditPolicySlots { clear, add } => {
                self.plan_policies(player, Loadout::Edit(clear, add))
            }
            ProgressionOrder::SetPolicySlots { placements } => {
                self.plan_policies(player, Loadout::Explicit(placements))
            }
        }
    }

    fn plan_policies(
        &self,
        player: &c6_state::Player,
        loadout: Loadout<'_>,
    ) -> Result<Plan, CommandError> {
        let Some(change) = government::prepare(&self.rules, &self.state, player, loadout)
            .map_err(|e| CommandError::Rule(e.into()))?
        else {
            return Ok(Plan::Unchanged);
        };
        Ok(Plan::SetPolicies(change))
    }

    pub(in crate::engine) fn apply_progression(
        &mut self,
        actor: PlayerId,
        plan: Plan,
        events: &mut Vec<crate::GameEvent>,
    ) {
        match plan {
            Plan::ChooseDedication(d) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_age(actor, |p| {
                    p.dedications.insert(d as usize);
                    p.dedication_choices -= 1;
                });
                events.push(crate::GameEvent::DedicationStarted {
                    player: actor,
                    dedication: d,
                });
                crate::traits::dedicated(&self.rules, &mut world, actor, d);
            }
            Plan::AppointGovernor(governor) => self.appoint_governor(actor, governor),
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
                // The combined order completes the appointment and its moment
                // before removing a previous occupant or assigning the new one.
                if !self
                    .state
                    .players()
                    .get(actor)
                    .unwrap()
                    .has_governor(governor)
                {
                    self.appoint_governor(actor, governor);
                }
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::loyalty::assign_governor(&self.rules, &mut world, actor, governor, city);
            }
            Plan::QueueTech(edit) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let mut p = world.player_mut(actor).unwrap();
                p.set_tech_queue(&edit.items);
                if edit.report_front {
                    events.push(crate::GameEvent::TechSelected {
                        player: actor,
                        tech: p.current_tech,
                    });
                }
                events.push(crate::GameEvent::TechQueueChanged { player: actor });
            }
            Plan::QueueCivic(edit) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let mut p = world.player_mut(actor).unwrap();
                p.set_civic_queue(&edit.items);
                if edit.report_front {
                    events.push(crate::GameEvent::CivicSelected {
                        player: actor,
                        civic: p.current_civic,
                    });
                }
                events.push(crate::GameEvent::CivicQueueChanged { player: actor });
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
            Plan::Unchanged => {}
            Plan::ConsiderGovernment => {
                self.state
                    .world_mut(&mut self.deltas)
                    .player_mut(actor)
                    .unwrap()
                    .set_government_review(c6_state::GovernmentReview::Considered);
            }
            Plan::SetPolicies(government::PolicyChange {
                slots,
                clear,
                enact,
                price,
            }) => {
                use c6_state::delta::GovernmentEvent::*;
                let turn = self.state.turn();
                let mut world = self.state.world_mut(&mut self.deltas);
                for kind in clear {
                    government::retract_policy_production(&self.rules, &mut world, actor, kind);
                    let mut player = world.player_mut(actor).unwrap();
                    let index = player
                        .active_policies
                        .iter()
                        .position(|&k| k == kind)
                        .unwrap();
                    player.remove_policy(index);
                    world.report_government(actor, PolicyCleared(kind));
                }
                for &kind in &enact {
                    world.player_mut(actor).unwrap().enact_policy(kind);
                    if gossip::current(
                        &self.rules,
                        world.state(),
                        actor,
                        None,
                        self.rules.policy(kind).prereq_civic,
                    ) {
                        gossip::notify(&mut world, Gossip::Policy(kind), actor, None);
                    }
                    world.report_government(actor, PolicyEnacted(kind));
                }
                world.report_government(actor, PoliciesChanged);
                let mut p = world.player_mut(actor).unwrap();
                if price > 0 {
                    *p.gold_mut() -= price;
                    p.set_policy_unlocked_this_turn(true);
                }
                p.set_last_policy_change(Some(turn));
                p.set_policy_slots(&slots);
                for kind in enact {
                    crate::economy::building_policies::attach(&self.rules, &mut world, actor, kind);
                }
                movement::borders::policies(&self.rules, &mut world, actor);
                crate::economy::power::government_changed(&self.rules, &mut world, actor);
            }
        }
    }
}
