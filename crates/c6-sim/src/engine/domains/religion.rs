use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
use crate::progression::religion;
use c6_core::{BeliefId, PlayerId, UnitId};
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
    pub(in crate::engine) fn religion(
        self,
        actor: PlayerId,
        command: &ReligionOrder,
    ) -> Result<(), CommandError> {
        let sim = self.sim();
        let (r, s, rt) = (sim.rules(), &sim.state, &sim.runtime);

        let identity = |kind: c6_rules::ReligionKind, name: Option<&str>| {
            if !s.available_religions().any(|k| k == kind) {
                return Err("religion already taken".into());
            }
            kind.identity(name).map_err(CommandError::from)
        };
        match *command {
            ReligionOrder::ActivateProphet { prophet } => {
                let city = religion::founding_site(r, s, actor, prophet)?;
                self.edit(|r, w, _| religion::activate_prophet(r, w, actor, prophet, city))
            }
            ReligionOrder::DefineReligion {
                kind,
                ref custom_name,
            } => {
                if !religion::can_define_religion(s, actor) {
                    return Err("no pending religion".into());
                }
                let identity = identity(kind, custom_name.as_deref())?;
                self.edit(|r, w, _| {
                    religion::define_religion(r, w, actor, identity, None);
                })
            }
            ReligionOrder::AddBelief { belief } => {
                let id = religion::can_add_belief(r, s, actor, belief)?;
                self.edit(|r, w, _| religion::add_belief(r, w, id, belief))
            }
            ReligionOrder::Evangelize { apostle } => {
                religion::can_earn_belief(r, s, actor, apostle)?;
                self.edit(|_, w, _| {
                    religion::earn_belief(w, actor, apostle);
                })
            }
            ReligionOrder::LaunchInquisition { apostle } => {
                let cost = religion::inquisition_cost(r, s, actor, apostle)?;
                self.edit(|r, w, _| {
                    if let Some(mut p) = w.player_mut(actor) {
                        p.set_launched_inquisition(true);
                        if let Some(rel) = p.religion {
                            gossip::notify(w, Gossip::Inquisition(rel), actor, None);
                        }
                    }
                    crate::progression::ages::record_with_rules(
                        r,
                        w,
                        actor,
                        crate::progression::ages::Moment::First(
                            crate::state::MomentKey::Inquisition,
                        ),
                    );
                    religion::spend_charges(w, apostle, cost);
                })
            }
            ReligionOrder::EvangelizeBelief { apostle, belief } => {
                let id = religion::can_evangelize(r, s, actor, apostle, belief)?;
                self.edit(|r, w, _| {
                    religion::earn_belief(w, actor, apostle);
                    religion::add_belief(r, w, id, belief);
                })
            }
            ReligionOrder::FoundPantheon { belief } => {
                religion::can_found_pantheon(r, s, actor, belief)?;
                self.edit(|r, w, _| {
                    religion::found_pantheon(r, w, actor, belief);
                })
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
                    r,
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
                self.edit(|r, w, _| {
                    religion::found(
                        r,
                        w,
                        actor,
                        prophet,
                        holy_city,
                        identity,
                        [founder_belief, follower_belief],
                    );
                })
            }
            ReligionOrder::ConvertBarbarians { unit } => {
                let targets = religion::conversion::targets(r, s, rt, actor, unit);
                if targets.is_empty() {
                    return Err("barbarian conversion unavailable".into());
                }
                self.edit(|r, w, _| {
                    religion::conversion::apply(r, w, actor, unit, targets);
                })
            }
            ReligionOrder::ReligiousHeal { unit } => {
                let targets = religion::guru::targets(r, s, rt, actor, unit)?;
                self.edit(|r, w, _| religion::guru::heal(r, w, unit, targets))
            }
            ReligionOrder::SpreadReligion { unit } => {
                let (city, religion) = religion::can_spread_religion(r, s, actor, unit)?;
                self.edit(|r, w, _| {
                    religion::apply_spread(r, w, unit, city, religion);
                })
            }
            ReligionOrder::RemoveHeresy { inquisitor } => {
                let (city, religion) = religion::spread_target(r, s, actor, inquisitor, true)?;
                self.edit(|r, w, _| {
                    religion::apply_spread(r, w, inquisitor, city, religion);
                })
            }
        }
    }
}
