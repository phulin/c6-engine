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
        let mut world = self.world_mut();
        world.appoint_governor(actor, governor);
        progression::ages::record(
            &mut world,
            actor,
            progression::ages::Moment::GovernorAppointed,
        );
    }
}

impl Dispatch<'_> {
    pub(in crate::engine) fn progression(
        self,
        command: &ProgressionOrder,
    ) -> Result<(), CommandError> {
        let actor = self.actor;
        let sim = self.sim();
        let (r, s) = (sim.rules(), &sim.state);
        let player = s
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;
        let set_tech = |edit: Option<Vec<TechKind>>, dispatch: Self| {
            if let Some(sim) = dispatch.commit() {
                let mut w = sim.world_mut();
                if let Some(edit) = edit {
                    w.set_tech_queue(actor, &edit);
                }
                if w.state().phase() == crate::state::Phase::BarbarianResearch
                    && w.state().active_player() == actor
                {
                    sim.resume_barbarians(actor);
                } else {
                    // A discovery during a raid cannot replay the opening.
                    if w.players().get(actor).unwrap().kind == crate::state::PlayerKind::Barbarian {
                        w.clear_research_reports(actor);
                    }
                    sim.finish_command(false);
                }
            }
            Ok(())
        };
        let set_civic = |edit: Option<Vec<CivicKind>>, dispatch: Self| {
            if let Some(w) = &mut dispatch.world() {
                if let Some(edit) = edit {
                    w.set_civic_queue(actor, &edit);
                }
            }
            Ok(())
        };
        let loadout = match *command {
            ProgressionOrder::ChooseDedication { dedication } => {
                if !progression::ages::available(player, s.world_era()).any(|d| d == dedication) {
                    return Err("dedication unavailable".into());
                }
                if let Some(w) = &mut self.world() {
                    w.choose_dedication(actor, dedication);
                    crate::traits::dedicated(w, actor, dedication);
                }
                return Ok(());
            }
            ProgressionOrder::AppointGovernor { governor } => {
                if !player.can_appoint_governor(governor) {
                    return Err("governor appointment unavailable".into());
                }
                if let Some(sim) = self.commit() {
                    sim.appoint_governor(actor, governor);
                }
                return Ok(());
            }
            ProgressionOrder::PromoteGovernor { promotion } => {
                if !player.can_promote_governor(promotion) {
                    return Err("governor promotion unavailable".into());
                }
                if let Some(w) = &mut self.world() {
                    let before = Influence::ambassador(w.state(), actor);
                    w.promote_governor(actor, promotion);
                    if let Some(before) = before {
                        before.resolve(w, actor);
                    }
                    progression::ages::record(
                        w,
                        actor,
                        progression::ages::Moment::GovernorPromoted(promotion.governor()),
                    );
                }
                return Ok(());
            }
            ProgressionOrder::AssignGovernor { governor, city } => {
                diplomacy::loyalty::can_assign_governor(s, actor, governor, city)?;
                if let Some(sim) = self.commit() {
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
                    let mut world = sim.world_mut();
                    diplomacy::loyalty::assign_governor(&mut world, actor, governor, city);
                }
                return Ok(());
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
                if let Some(w) = &mut self.world() {
                    progression::government::adopt(w, actor, government);
                }
                return Ok(());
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
                if let Some(w) = &mut self.world() {
                    w.change_gold(actor, -price);
                    w.set_policy_unlocked_this_turn(actor, true);
                }
                return Ok(());
            }
            ProgressionOrder::ConsiderGovernment => {
                if !government::needs_review(s, player) {
                    return Err("no pending government review".into());
                }
                if let Some(w) = &mut self.world() {
                    w.set_government_review(actor, crate::state::GovernmentReview::Considered);
                }
                return Ok(());
            }
            ProgressionOrder::SetPolicies { ref policies } => Loadout::Auto(policies),
            ProgressionOrder::EditPolicySlots { ref clear, ref add } => Loadout::Edit(clear, add),
            ProgressionOrder::SetPolicySlots { ref placements } => Loadout::Explicit(placements),
        };
        let change = government::prepare(r, s, player, loadout)?;
        if let Some(w) = &mut self.world() {
            if let Some(change) = change {
                change.apply(w, actor);
            }
        }
        Ok(())
    }
}
