//! Operations can issue an order before the field scan. After that scan,
//! only contests ahead of the selected field action may interrupt it.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opening {
    Pillage,
    Siege,
    Support,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Contest {
    Camps,
    Capture(Priority),
    Plunder,
    Loot,
    Shelter(Priority),
    LowOccupation,
}

impl Contest {
    fn precedes(self, field: Priority) -> bool {
        match self {
            Self::Camps => field > Priority::High,
            Self::Capture(priority) => field >= priority,
            Self::Plunder => field >= Priority::Plunder,
            Self::Loot => field > Priority::Plunder,
            Self::Shelter(priority) => field > priority,
            // An equal-priority occupation also has to beat the first
            // eligible volley anchor in plot order.
            Self::LowOccupation => field >= Priority::Low,
        }
    }
}

struct Stages {
    opening: &'static [Opening],
    contests: &'static [Contest],
}

impl Stages {
    fn for_player(kind: PlayerKind) -> Self {
        use Contest::*;
        use Opening::*;
        match kind {
            PlayerKind::Barbarian => Self {
                opening: &[],
                contests: &[
                    Camps,
                    Capture(Priority::BarbarianCapture),
                    Plunder,
                    Loot,
                    Shelter(Priority::Safety),
                    LowOccupation,
                ],
            },
            PlayerKind::CityState => Self {
                opening: &[Support],
                contests: &[
                    Shelter(Priority::MinorSafety),
                    Capture(Priority::Capture),
                    LowOccupation,
                ],
            },
            PlayerKind::FreeCities => Self {
                opening: &[],
                contests: &[Shelter(Priority::Safety), LowOccupation],
            },
            _ => Self {
                opening: &[Pillage, Siege],
                contests: &[Shelter(Priority::Safety), LowOccupation],
            },
        }
    }
}

fn attack_pass(tier: Priority) -> Option<usize> {
    match tier {
        Priority::High => Some(0),
        Priority::Medium => Some(1),
        Priority::Low => Some(2),
        _ => None,
    }
}

impl MinorSeat {
    // Run one operation's ordered children to completion before the
    // next tree gets a turn. A prepared volley survives command boundaries.
    pub(in crate::npc) fn assault_attacks(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
        tribe: c6_core::TribeId,
    ) -> Option<Command> {
        use raiders::AttackPass as Pass;
        self.raid_attacks(v, targets, q, Pass::AssaultMarch)
            .or_else(|| {
                self.activation.volley.siege.next(
                    &self.activation.battle.plans,
                    v,
                    &self.operations,
                    q,
                    Some(tribe),
                    &[],
                    None,
                )
            })
            .or_else(|| self.raid_attacks(v, targets, q, Pass::Siege))
    }

    pub(in crate::npc) fn team_action(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
        assault: bool,
    ) -> Option<Command> {
        use raiders::AttackPass as Pass;
        if assault {
            self.operation_pillage(v, targets, q, true)
        } else {
            self.raid_attacks(v, targets, q, Pass::RaidUnits)
                .or_else(|| self.operation_pillage(v, targets, q, false))
                .or_else(|| self.raid_attacks(v, targets, q, Pass::RaidCity))
                .or_else(|| self.protect_raiders(v, q, &mut targets.influence))
        }
    }

    pub(in crate::npc) fn next_shot(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        // Finish and revalidate existing orders before planning any new ones.
        if let Some(cmd) = self
            .next_occupation(v, targets, q)
            .or_else(|| self.fire(v, targets, q))
        {
            return Some(cmd);
        }
        let stages = Stages::for_player(v.player().kind);
        for stage in stages.opening {
            let cmd = match stage {
                Opening::Pillage => self.operation_pillage(v, targets, q, false),
                Opening::Siege => self.activation.volley.siege.next(
                    &self.activation.battle.plans,
                    v,
                    &self.operations,
                    q,
                    None,
                    &self.activation.done,
                    None,
                ),
                Opening::Support => self.support(v),
            };
            if cmd.is_some() {
                return cmd;
            }
        }

        let field = self.collect_field(v, targets);
        for &stage in stages.contests {
            if !stage.precedes(field.priority) {
                continue;
            }
            let cmd = match stage {
                Contest::Camps => self.defend_camps(v, targets, q),
                Contest::Capture(_) => self
                    .capture_on_entry(v, targets, q)
                    .map(|order| order.issue(&mut self.activation)),
                Contest::Plunder => self.occupy_target(v, targets, q, Priority::Plunder, None),
                Contest::Loot => self.loot(v, targets, q),
                Contest::Shelter(_) if self.activation.can_reposition() => {
                    self.shelter(v, targets, q)
                }
                Contest::Shelter(_) => None,
                Contest::LowOccupation => self.occupy_target(
                    v,
                    targets,
                    q,
                    Priority::Low,
                    volley::anchor(&field.shots, Priority::Low).map(|p| p.index()),
                ),
            };
            if cmd.is_some() {
                return cmd;
            }
        }

        // PlotAttackUnitMoves visits each anchor once, even if the
        // target survives and previously deferred troops could now fire.
        if v.player().kind == PlayerKind::CityState
            && let Some(index) = attack_pass(field.priority)
            && let Some(plot) = volley::anchor(&field.shots, field.priority)
        {
            self.activation.field_orders.anchors[index] = Some(plot);
        }
        self.activation
            .volley
            .plan(v, Some(&field.recruits), field.shots, field.priority);
        self.fire(v, targets, q)
            .or_else(|| self.issue_deferred(v, field.deferred?))
    }

    pub(in crate::npc) fn fire(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        self.activation.volley.next(
            v,
            &self.activation.battle,
            targets,
            &self.operations,
            q,
            &mut self.activation.done,
        )
    }

    fn issue_deferred(
        &mut self,
        v: &PlayerView<'_>,
        (unit, cmd): (UnitId, Command),
    ) -> Option<Command> {
        self.activation.done.push(unit);
        // Only clear the selected candidate. Earlier priorities may have
        // superseded a possible promotion during the scan.
        if let Command::Unit(UnitOrder::PromoteUnit { promotion, .. }) = &cmd
            && v.can_cancel(unit)
        {
            self.activation.queue(PendingStep::Promote {
                unit: PendingActor::for_unit(v, &self.operations, unit),
                from: v.own_unit(unit)?.plot,
                promotion: *promotion,
            });
            return Some(Command::Movement(MovementOrder::Cancel { unit }));
        }
        Some(cmd)
    }
}

// The scan is deliberately source-major. A guard cannot start a volley,
// and non-expedition shots only prune later sources after recruitment.
// Keep the first equal fallback even if a later, better volley fails
// revalidation. Never search the same source again to reconstruct it.
struct Field {
    shots: Vec<Shot>,
    recruits: volley::Recruitment,
    priority: Priority,
    deferred: Option<(UnitId, Command)>,
}

impl Default for Field {
    fn default() -> Self {
        Self {
            shots: Vec::new(),
            recruits: volley::Recruitment::default(),
            priority: Priority::Improve,
            deferred: None,
        }
    }
}

impl Field {
    fn improve(&mut self, v: &PlayerView<'_>, id: UnitId) {
        if self.deferred.is_none()
            && let Some(&improvement) = v.legal_improvements(id).first()
        {
            self.deferred = Some((
                id,
                Command::Unit(UnitOrder::ImproveTile {
                    builder: id,
                    improvement,
                }),
            ));
        }
    }

    fn consider(
        &mut self,
        id: UnitId,
        priority: Priority,
        candidate: impl FnOnce() -> Option<Command>,
    ) {
        if priority < self.priority
            && let Some(cmd) = candidate()
        {
            self.priority = priority;
            self.deferred = Some((id, cmd));
        }
    }
}

impl MinorSeat {
    fn collect_field(&self, v: &PlayerView<'_>, targets: &mut Targets) -> Field {
        let minor = v.player().kind == PlayerKind::CityState;
        let mut field = Field::default();
        for (id, u) in v.units_in_slot_order() {
            if u.movement.is_zero() || !self.activation.available(id) {
                continue;
            }
            let def = v.rules().unit(u.kind);
            if def.flags.can_improve && v.player().kind == PlayerKind::FreeCities {
                let action = c6_sim::BuilderAction::RepairImprovement;
                if field.deferred.is_none()
                    && v.repairable_improvement(u.plot).is_some()
                    && v.builder_action_yields(id, action).is_some()
                {
                    field.deferred = Some((
                        id,
                        Command::Unit(UnitOrder::BuilderAction {
                            builder: id,
                            action,
                        }),
                    ));
                }
            } else if def.flags.can_improve && !minor {
                field.improve(v, id);
            }
            let role = TacticalOrder::for_unit(v, &self.operations, id);
            let order = role.as_ref();
            // TacticalAiRecruiter skips explorers with the explorer pseudo-yield.
            // Ships assigned to explore remain tactical until they have a report.
            if !def.is_combat()
                || matches!(order, Some(Scout { .. })) && !refuge::tactical(v, u)
                || minor && !refuge::tactical(v, u) && !self.defense_reserved(v, id)
                || matches!(
                    order,
                    Some(
                        EscortCaptive { .. }
                            | Scout {
                                report: Some(_),
                                ..
                            }
                            | RaidCity { .. }
                            | FreeCityAssault { .. }
                    )
                )
            {
                continue;
            }

            if minor {
                field.consider(id, Priority::Promotion, || {
                    self.promotion(v, u).map(|promotion| {
                        Command::Unit(UnitOrder::PromoteUnit {
                            unit: id,
                            promotion,
                        })
                    })
                });
                field.consider(id, Priority::Formation, || field::merge(v, u, self));
            }
            let prior = field.priority;
            self.collect_source(v, targets, u, order, &mut field);
            if minor {
                // Admission follows the complete responder list. Keep
                // deferred promotions and formations until that review.
                field.priority = prior;
            }
        }
        if minor {
            field.recruits.release(v, &self.standing, &mut field.shots);
            for shot in &mut field.shots {
                if let Some(index) = attack_pass(shot.priority)
                    && self.activation.field_orders.anchors[index]
                        .is_some_and(|plot| shot.target_plot <= plot)
                {
                    shot.can_anchor = false;
                }
                if shot.can_anchor && !shot.guard {
                    field.priority = field.priority.min(shot.priority);
                }
            }
        }
        field
    }

    fn collect_source(
        &self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        u: &Unit,
        order: Option<&TacticalOrder<'_>>,
        field: &mut Field,
    ) {
        let id = u.id;
        let def = v.rules().unit(u.kind);
        let Field {
            shots,
            recruits,
            priority,
            ..
        } = field;
        let start = shots.len();
        if !targets.support.is_empty() && self.activation.can_reposition() {
            support::collect(
                v,
                targets,
                &self.activation.battle.plans,
                u,
                &self.operations,
                shots,
                priority,
            );
        }
        // XP2 plans turn-one movement only for sources that have not
        // moved. Scouts, home garrisons and aircraft never reposition here.
        if u.attacks_remaining > 0 && def.domain != Domain::Air {
            let stationary = !self.activation.can_reposition()
                || matches!(order, Some(Garrison { .. }))
                || v.player().kind != PlayerKind::CityState
                    && matches!(order,Some(DefendHome{home_plot,..}|Relief{home_plot,..}) if *home_plot==u.plot);
            let before = shots.len();
            volley::collect(
                v,
                &self.activation.battle,
                targets,
                u,
                &self.operations,
                shots,
                priority,
                volley::Scope::Field,
            );
            if stationary {
                shots
                    .extract_if(before.., |s| s.origin != u.plot)
                    .for_each(drop);
            }
        } else if def.domain == Domain::Air && targets.in_range(v, u) {
            for attack in v.iter_attacks_matching(id, |p| {
                !(order.and_then(nearby_group).is_some()
                    && matches!(p.target, CombatTarget::Unit(_)))
                    && eligible(
                        v,
                        &self.activation.battle,
                        u,
                        order,
                        p.target,
                        p.target_plot,
                    )
            }) {
                let tier = match attack.target {
                    CombatTarget::Unit(id) => {
                        v.visible_threat(id).map(|t| super::priority(v, targets, t))
                    }
                    _ => None,
                };
                if let Some(prediction) = Prediction::simulate(v, u, attack, u.plot, 1, tier)
                    && let Some(shot) =
                        evaluate(v, targets, u, order, prediction, attack.target_hp, false)
                    && shot.priority <= *priority
                {
                    if !shot.guard
                        && matches!(order, Some(RaidCity { .. } | FreeCityAssault { .. }))
                    {
                        *priority = shot.priority;
                    }
                    shots.push(shot);
                }
            }
        }
        recruits.finish_source(
            v,
            targets,
            &self.activation.battle.plans,
            u,
            &mut shots[start..],
            priority,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_earlier_contests_run_and_equal_tiers_keep_the_native_tiebreak() {
        use Contest::*;
        use PlayerKind::*;
        use Priority::*;
        let active = |kind, priority| {
            Stages::for_player(kind)
                .contests
                .iter()
                .copied()
                .filter(|s| s.precedes(priority))
                .collect::<Vec<_>>()
        };
        assert!(active(Barbarian, High).is_empty());
        assert_eq!(
            active(Barbarian, BarbarianCapture),
            [Camps, Contest::Capture(BarbarianCapture)]
        );
        assert_eq!(
            active(Barbarian, Priority::Plunder),
            [Camps, Contest::Capture(BarbarianCapture), Contest::Plunder]
        );
        assert_eq!(
            active(Barbarian, Medium),
            [
                Camps,
                Contest::Capture(BarbarianCapture),
                Contest::Plunder,
                Loot
            ]
        );
        assert_eq!(active(CityState, Medium), [Shelter(MinorSafety)]);
        assert_eq!(
            active(CityState, Priority::Capture),
            [Shelter(MinorSafety), Contest::Capture(Priority::Capture)]
        );
        assert!(active(FreeCities, Medium).is_empty());
        assert_eq!(active(FreeCities, Low), [Shelter(Safety), LowOccupation]);
    }

    #[test]
    fn promotion_displaces_formation_but_equal_sources_never_replace_it() {
        let mut field = Field::default();
        let first = UnitId::new(2);
        let second = UnitId::new(3);
        field.consider(first, Priority::Formation, || Some(Command::EndTurn));
        let cmd = Command::Movement(MovementOrder::Cancel { unit: second });
        field.consider(second, Priority::Promotion, || Some(cmd.clone()));
        field.consider(first, Priority::Promotion, || panic!("already tied"));
        field.consider(first, Priority::Formation, || panic!("already outranked"));
        assert_eq!(field.priority, Priority::Promotion);
        assert_eq!(field.deferred, Some((second, cmd)));
    }
}
