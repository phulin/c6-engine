mod queue;
use crate::diplomacy::influence::Influence;
use crate::engine::dispatch::Dispatch;
use crate::engine::{CommandError, Simulator};
use crate::progression::government::{self, Loadout};
use crate::{diplomacy, progression};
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
        placements: Vec<crate::state::PolicyPlacement>,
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
    /// Clear selected slots, then fill or replace slots in the supplied order.
    /// A card may return to its original position in the same command.
    EditPolicySlots {
        clear: Vec<crate::state::PolicyPosition>,
        add: Vec<crate::state::PolicyPlacement>,
    },
}

impl Simulator {
    fn appoint_governor(&mut self, actor: PlayerId, governor: GovernorKind) {
        let mut world = self.state.live_world(&self.rules, &mut self.runtime);
        world.appoint_governor(actor, governor);
        progression::ages::record_with_rules(
            &self.rules,
            &mut world,
            actor,
            progression::ages::Moment::GovernorAppointed,
        );
    }
}

impl Dispatch<'_> {
    pub(in crate::engine) fn progression(
        self,
        actor: PlayerId,
        command: &ProgressionOrder,
    ) -> Result<(), CommandError> {
        let sim = self.sim();
        let (r, s) = (sim.rules(), &sim.state);
        let player = s
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;
        let set_tech = |edit: Option<queue::Edit<TechKind>>, dispatch: Self| {
            dispatch.edit(|_, w, events| {
                let Some(edit) = edit else { return };
                let mut p = w.player_mut(actor).unwrap();
                p.set_tech_queue(&edit.items);
                if edit.report_front {
                    events.push(crate::GameEvent::TechSelected {
                        player: actor,
                        tech: p.current_tech,
                    });
                }
                events.push(crate::GameEvent::TechQueueChanged { player: actor });
            })
        };
        let set_civic = |edit: Option<queue::Edit<CivicKind>>, dispatch: Self| {
            dispatch.edit(|_, w, events| {
                let Some(edit) = edit else { return };
                let mut p = w.player_mut(actor).unwrap();
                p.set_civic_queue(&edit.items);
                if edit.report_front {
                    events.push(crate::GameEvent::CivicSelected {
                        player: actor,
                        civic: p.current_civic,
                    });
                }
                events.push(crate::GameEvent::CivicQueueChanged { player: actor });
            })
        };
        let loadout = match *command {
            ProgressionOrder::ChooseDedication { dedication } => {
                if !progression::ages::available(player, s.world_era()).any(|d| d == dedication) {
                    return Err("dedication unavailable".into());
                }
                return self.edit(|r, w, events| {
                    w.edit_age(actor, |p| {
                        p.dedications.insert(dedication as usize);
                        p.dedication_choices -= 1;
                    });
                    events.push(crate::GameEvent::DedicationStarted {
                        player: actor,
                        dedication,
                    });
                    crate::traits::dedicated(r, w, actor, dedication);
                });
            }
            ProgressionOrder::AppointGovernor { governor } => {
                if !player.can_appoint_governor(governor) {
                    return Err("governor appointment unavailable".into());
                }
                return self.apply(|sim, _| sim.appoint_governor(actor, governor));
            }
            ProgressionOrder::PromoteGovernor { promotion } => {
                if !player.can_promote_governor(promotion) {
                    return Err("governor promotion unavailable".into());
                }
                return self.edit(|r, w, _| {
                    let before = Influence::ambassador(w.state(), actor);
                    w.promote_governor_with_rules(r, actor, promotion);
                    if let Some(before) = before {
                        before.resolve(r, w, actor);
                    }
                    progression::ages::record_with_rules(
                        r,
                        w,
                        actor,
                        progression::ages::Moment::GovernorPromoted(promotion.governor()),
                    );
                });
            }
            ProgressionOrder::AssignGovernor { governor, city } => {
                diplomacy::loyalty::can_assign_governor(s, actor, governor, city)?;
                return self.apply(|sim, _| {
                    // The combined order completes the appointment and its moment
                    // before removing a previous occupant or assigning the new one.
                    if !sim
                        .state
                        .players()
                        .get(actor)
                        .unwrap()
                        .has_governor(governor)
                    {
                        sim.appoint_governor(actor, governor);
                    }
                    let mut world = sim.state.live_world(&sim.rules, &mut sim.runtime);
                    diplomacy::loyalty::assign_governor(
                        &sim.rules, &mut world, actor, governor, city,
                    );
                });
            }
            ProgressionOrder::QueueTech {
                ref selection,
                mode,
            } => return set_tech(sim.tech_edit(player, selection, mode)?, self),
            ProgressionOrder::ChooseTech { tech } => {
                return set_tech(
                    sim.tech_edit(
                        player,
                        &ResearchSelection::Single(tech),
                        ResearchMode::Exclusive,
                    )?,
                    self,
                );
            }
            ProgressionOrder::QueueCivic {
                ref selection,
                mode,
            } => return set_civic(sim.civic_edit(player, selection, mode)?, self),
            ProgressionOrder::ChooseCivic { civic } => {
                return set_civic(
                    sim.civic_edit(
                        player,
                        &ResearchSelection::Single(civic),
                        ResearchMode::Exclusive,
                    )?,
                    self,
                );
            }
            ProgressionOrder::SetGovernment { government } => {
                progression::can_adopt_government(r, s, actor, government)?;
                return self.edit(|r, w, _| {
                    progression::government::adopt(r, w, actor, government);
                });
            }
            ProgressionOrder::UnlockPolicies => {
                let price = progression::policy_unlock_cost(r, s, actor);
                if price <= 0
                    || player.last_policy_change == Some(s.turn())
                    || player.gold < price
                    || player.government.is_none()
                {
                    return Err("cannot purchase a policy unlock".into());
                }
                return self.edit(|_, w, _| {
                    let mut player = w.player_mut(actor).unwrap();
                    *player.gold_mut() -= price;
                    player.set_policy_unlocked_this_turn(true);
                });
            }
            ProgressionOrder::ConsiderGovernment => {
                if !government::needs_review(s, player) {
                    return Err("no pending government review".into());
                }
                return self.edit(|_, w, _| {
                    w.player_mut(actor)
                        .unwrap()
                        .set_government_review(crate::state::GovernmentReview::Considered);
                });
            }
            ProgressionOrder::SetPolicies { ref policies } => Loadout::Auto(policies),
            ProgressionOrder::EditPolicySlots { ref clear, ref add } => Loadout::Edit(clear, add),
            ProgressionOrder::SetPolicySlots { ref placements } => Loadout::Explicit(placements),
        };
        let change = government::prepare(r, s, player, loadout)?;
        self.edit(|r, w, _| {
            if let Some(change) = change {
                change.apply(r, w, actor);
            }
        })
    }
}
