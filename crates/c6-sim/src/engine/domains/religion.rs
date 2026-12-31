use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
use crate::progression::religion;
use c6_core::{BeliefId, UnitId};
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

impl Dispatch<'_> {
    pub(in crate::engine) fn religion(self, command: &ReligionOrder) -> Result<(), CommandError> {
        let actor = self.actor;
        let s = self.state();

        let identity = |kind: c6_rules::ReligionKind, name: Option<&str>| {
            s.available_religions()
                .find(|&k| k == kind)
                .map(|k| k.identity(name))
                .ok_or_else(|| CommandError::from("religion already taken"))
        };
        match *command {
            ReligionOrder::ActivateProphet { prophet } => {
                let city = religion::founding_site(s, actor, prophet)?;
                if let Some(w) = &mut self.world() {
                    religion::activate_prophet(w, actor, prophet, city);
                    w.react(actor, crate::runtime::Signal::ReligionCreated);
                    let earned = w
                        .players()
                        .get(actor)
                        .unwrap()
                        .religion_progress
                        .unspent_beliefs;
                    for _ in 0..earned {
                        w.react(actor, crate::runtime::Signal::BeliefEarned);
                    }
                }
                Ok(())
            }
            ReligionOrder::DefineReligion {
                kind,
                ref custom_name,
            } => {
                if !religion::can_define_religion(s, actor) {
                    return Err("no pending religion".into());
                }
                let identity = identity(kind, custom_name.as_deref())?;
                if let Some(w) = &mut self.world() {
                    religion::define_religion(w, actor, identity, None);
                }
                Ok(())
            }
            ReligionOrder::AddBelief { belief } => {
                let id = religion::can_add_belief(s, actor, belief)?;
                if let Some(w) = &mut self.world() {
                    religion::add_belief(w, id, belief);
                }
                Ok(())
            }
            ReligionOrder::Evangelize { apostle } => {
                religion::can_earn_belief(s, actor, apostle)?;
                if let Some(w) = &mut self.world() {
                    religion::earn_belief(w, actor, apostle);
                    w.react(actor, crate::runtime::Signal::BeliefEarned);
                }
                Ok(())
            }
            ReligionOrder::LaunchInquisition { apostle } => {
                let cost = religion::inquisition_cost(s, actor, apostle)?;
                if let Some(w) = &mut self.world() {
                    {
                        w.set_launched_inquisition(actor, true);
                        if let Some(rel) = w.players().get(actor).unwrap().religion {
                            gossip::notify(w, Gossip::Inquisition(rel), actor, None);
                        }
                    }
                    crate::progression::ages::record(
                        w,
                        actor,
                        crate::progression::ages::Moment::First(
                            crate::state::MomentKey::Inquisition,
                        ),
                    );
                    if cost >= w.unit(apostle).charges {
                        w.delay_unit_death(apostle);
                    } else {
                        religion::spend_charges(w, apostle, cost);
                    }
                }
                Ok(())
            }
            ReligionOrder::EvangelizeBelief { apostle, belief } => {
                let id = religion::can_evangelize(s, actor, apostle, belief)?;
                if let Some(w) = &mut self.world() {
                    religion::earn_belief(w, actor, apostle);
                    religion::add_belief(w, id, belief);
                }
                Ok(())
            }
            ReligionOrder::FoundPantheon { belief } => {
                religion::can_found_pantheon(s, actor, belief)?;
                if let Some(w) = &mut self.world() {
                    religion::found_pantheon(w, actor, belief);
                }
                Ok(())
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
                    s,
                    actor,
                    prophet,
                    founder_belief,
                    follower_belief,
                )?;
                let identity = if let ReligionOrder::FoundReligionAs {
                    kind, custom_name, ..
                } = command
                {
                    identity(*kind, custom_name.as_deref())?
                } else {
                    s.default_religion().ok_or("no available named religion")?
                };
                if let Some(w) = &mut self.world() {
                    religion::found(
                        w,
                        actor,
                        prophet,
                        holy_city,
                        identity,
                        [founder_belief, follower_belief],
                    );
                }
                Ok(())
            }
            ReligionOrder::ConvertBarbarians { unit } => {
                let targets = religion::conversion::targets(s, actor, unit);
                if targets.is_empty() {
                    return Err("barbarian conversion unavailable".into());
                }
                if let Some(w) = &mut self.world() {
                    religion::conversion::apply(w, actor, unit, targets);
                }
                Ok(())
            }
            ReligionOrder::ReligiousHeal { unit } => {
                let targets = religion::guru::targets(s, actor, unit)?;
                if let Some(w) = &mut self.world() {
                    religion::guru::heal(w, unit, targets);
                }
                Ok(())
            }
            ReligionOrder::SpreadReligion { unit } => {
                let (city, religion) = religion::can_spread_religion(s, actor, unit)?;
                if let Some(w) = &mut self.world() {
                    religion::apply_spread(w, unit, city, religion);
                }
                Ok(())
            }
            ReligionOrder::RemoveHeresy { inquisitor } => {
                let (city, religion) = religion::spread_target(s, actor, inquisitor, true)?;
                if let Some(w) = &mut self.world() {
                    religion::apply_spread(w, inquisitor, city, religion);
                }
                Ok(())
            }
        }
    }
}
