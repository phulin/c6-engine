use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::engine::{CommandError, Simulator};
use crate::progression::religion;
use c6_core::{BeliefId, CityId, PlayerId, UnitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReligionOrder {
    ActivateProphet {
        prophet: UnitId,
    },
    DefineReligion {
        kind: c6_rules::ReligionKind,
        custom_name: Option<String>,
    },
    AddBelief {
        belief: BeliefId,
    },
    Evangelize {
        apostle: UnitId,
    },
    LaunchInquisition {
        apostle: UnitId,
    },
    RemoveHeresy {
        inquisitor: UnitId,
    },
    EvangelizeBelief {
        apostle: UnitId,
        belief: BeliefId,
    },
    FoundPantheon {
        belief: BeliefId,
    },
    /// Driver shorthand picks the first available named religion.
    FoundReligion {
        prophet: UnitId,
        /// The second founding choice can be Founder, Worship or Enhancer.
        /// Preserve the original command field name for recorded games.
        founder_belief: BeliefId,
        follower_belief: BeliefId,
    },
    SpreadReligion {
        unit: UnitId,
    },
    ConvertBarbarians {
        unit: UnitId,
    },
    ReligiousHeal {
        unit: UnitId,
    },
    FoundReligionAs {
        prophet: UnitId,
        kind: c6_rules::ReligionKind,
        custom_name: Option<String>,
        founder_belief: BeliefId,
        follower_belief: BeliefId,
    },
}

pub(in crate::engine) enum Plan {
    ConvertBarbarians(UnitId, Vec<UnitId>),
    ReligiousHeal(UnitId, Vec<UnitId>),
    LaunchInquisition(UnitId, u8),
    ActivateProphet(UnitId, CityId),
    DefineReligion(c6_rules::ReligionIdentity),
    AddBelief(c6_core::ReligionId, BeliefId),
    Evangelize(UnitId, Option<(c6_core::ReligionId, BeliefId)>),
    FoundPantheon(BeliefId),
    FoundReligion {
        prophet: UnitId,
        holy_city: CityId,
        identity: c6_rules::ReligionIdentity,
        founder_belief: BeliefId,
        follower_belief: BeliefId,
    },
    SpreadReligion {
        unit: UnitId,
        city: CityId,
        religion: c6_core::ReligionId,
    },
}

impl Simulator {
    pub(in crate::engine) fn prepare_religion(
        &self,
        actor: PlayerId,
        command: &ReligionOrder,
    ) -> Result<Plan, CommandError> {
        let identity = |kind: c6_rules::ReligionKind, name: Option<&str>| {
            if !self.state.available_religions().any(|k| k == kind) {
                return Err(CommandError::Rule("religion already taken".into()));
            }
            kind.identity(name)
                .map_err(|m| CommandError::Rule(m.into()))
        };
        match command {
            ReligionOrder::ActivateProphet { prophet } => {
                religion::founding_site(&self.rules, &self.state, actor, *prophet)
                    .map(|city| Plan::ActivateProphet(*prophet, city))
                    .map_err(|m| CommandError::Rule(m.into()))
            }
            ReligionOrder::DefineReligion { kind, custom_name } => {
                if !religion::can_define_religion(&self.state, actor) {
                    return Err(CommandError::Rule("no pending religion".into()));
                }
                identity(*kind, custom_name.as_deref()).map(Plan::DefineReligion)
            }
            ReligionOrder::AddBelief { belief } => {
                religion::can_add_belief(&self.rules, &self.state, actor, *belief)
                    .map(|id| Plan::AddBelief(id, *belief))
                    .map_err(|m| CommandError::Rule(m.into()))
            }
            ReligionOrder::Evangelize { apostle } => {
                religion::can_earn_belief(&self.rules, &self.state, actor, *apostle)
                    .map(|_| Plan::Evangelize(*apostle, None))
                    .map_err(|m| CommandError::Rule(m.into()))
            }
            ReligionOrder::LaunchInquisition { apostle } => {
                religion::inquisition_cost(&self.rules, &self.state, actor, *apostle)
                    .map(|n| Plan::LaunchInquisition(*apostle, n))
                    .map_err(|m| CommandError::Rule(m.into()))
            }
            ReligionOrder::RemoveHeresy { inquisitor } => {
                let (city, religion) =
                    religion::spread_target(&self.rules, &self.state, actor, *inquisitor, true)
                        .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SpreadReligion {
                    unit: *inquisitor,
                    city,
                    religion,
                })
            }
            ReligionOrder::EvangelizeBelief { apostle, belief } => {
                religion::can_evangelize(&self.rules, &self.state, actor, *apostle, *belief)
                    .map(|r| Plan::Evangelize(*apostle, Some((r, *belief))))
                    .map_err(|m| CommandError::Rule(m.into()))
            }
            ReligionOrder::FoundPantheon { belief } => {
                religion::can_found_pantheon(&self.rules, &self.state, actor, *belief)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundPantheon(*belief))
            }
            ReligionOrder::FoundReligion {
                prophet,
                founder_belief,
                follower_belief,
            }
            | ReligionOrder::FoundReligionAs {
                prophet,
                founder_belief,
                follower_belief,
                ..
            } => {
                let holy_city = religion::can_found_religion(
                    &self.rules,
                    &self.state,
                    actor,
                    *prophet,
                    *founder_belief,
                    *follower_belief,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                let identity = if let ReligionOrder::FoundReligionAs {
                    kind, custom_name, ..
                } = command
                {
                    identity(*kind, custom_name.as_deref())?
                } else {
                    self.state
                        .default_religion()
                        .ok_or_else(|| CommandError::Rule("no available named religion".into()))?
                };
                Ok(Plan::FoundReligion {
                    identity,
                    prophet: *prophet,
                    holy_city,
                    founder_belief: *founder_belief,
                    follower_belief: *follower_belief,
                })
            }
            ReligionOrder::ConvertBarbarians { unit } => {
                let targets = religion::conversion::targets(
                    &self.rules,
                    &self.state,
                    &self.runtime,
                    actor,
                    *unit,
                );
                if targets.is_empty() {
                    return Err(CommandError::Rule(
                        "barbarian conversion unavailable".into(),
                    ));
                }
                Ok(Plan::ConvertBarbarians(*unit, targets))
            }
            ReligionOrder::ReligiousHeal { unit } => {
                religion::guru::targets(&self.rules, &self.state, &self.runtime, actor, *unit)
                    .map(|targets| Plan::ReligiousHeal(*unit, targets))
                    .map_err(|m| CommandError::Rule(m.into()))
            }
            ReligionOrder::SpreadReligion { unit } => {
                let (city, religion) =
                    religion::can_spread_religion(&self.rules, &self.state, actor, *unit)
                        .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SpreadReligion {
                    unit: *unit,
                    city,
                    religion,
                })
            }
        }
    }

    pub(in crate::engine) fn apply_religion(&mut self, actor: PlayerId, plan: Plan) {
        match plan {
            Plan::ConvertBarbarians(unit, targets) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                religion::conversion::apply(&self.rules, &mut world, actor, unit, targets);
            }
            Plan::ReligiousHeal(unit, targets) => religion::guru::heal(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                unit,
                targets,
            ),
            Plan::LaunchInquisition(apostle, cost) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(mut p) = world.player_mut(actor) {
                    p.set_launched_inquisition(true);
                    if let Some(rel) = p.religion {
                        gossip::notify(&mut world, Gossip::Inquisition(rel), actor, None);
                    }
                }
                crate::progression::ages::record_with_rules(
                    &self.rules,
                    &mut world,
                    actor,
                    crate::progression::ages::Moment::First(c6_state::MomentKey::Inquisition),
                );
                religion::spend_charges(&mut world, apostle, cost);
            }
            Plan::ActivateProphet(prophet, city) => religion::activate_prophet(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                prophet,
                city,
            ),
            Plan::DefineReligion(identity) => {
                religion::define_religion(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    actor,
                    identity,
                    None,
                );
            }
            Plan::AddBelief(id, belief) => religion::add_belief(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                id,
                belief,
            ),
            Plan::Evangelize(apostle, choice) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                religion::earn_belief(&mut world, actor, apostle);
                if let Some((id, belief)) = choice {
                    religion::add_belief(&self.rules, &mut world, id, belief);
                }
            }
            Plan::FoundPantheon(belief) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                religion::found_pantheon(&self.rules, &mut world, actor, belief);
            }
            Plan::FoundReligion {
                identity,
                prophet,
                holy_city,
                founder_belief,
                follower_belief,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                religion::found(
                    &self.rules,
                    &mut world,
                    actor,
                    prophet,
                    holy_city,
                    identity,
                    [founder_belief, follower_belief],
                );
            }
            Plan::SpreadReligion {
                unit,
                city,
                religion,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                religion::apply_spread(&self.rules, &mut world, unit, city, religion);
            }
        }
    }
}
