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
                    &mut self.activation.done,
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
        while let Some(stage) = stages.opening.get(self.activation.field_orders.opening) {
            let cmd = match stage {
                Opening::Pillage => self.operation_pillage(v, targets, q, false),
                Opening::Siege => self.activation.volley.siege.next(
                    &self.activation.battle.plans,
                    v,
                    &self.operations,
                    q,
                    None,
                    &mut self.activation.done,
                    None,
                ),
                Opening::Support => self.support(v),
            };
            if cmd.is_some() {
                return cmd;
            }
            self.activation.field_orders.opening += 1;
        }

        loop {
            let mut field = self.collect_field(v, targets);
            while let Some(&stage) = stages.contests.get(self.activation.field_orders.contest) {
                if !stage.precedes(field.priority) {
                    break;
                }
                self.activation.field_orders.floor = Some(match stage {
                    Contest::Camps => Priority::BarbarianCapture,
                    Contest::Shelter(Priority::MinorSafety) => Priority::Medium,
                    Contest::Shelter(_) | Contest::Capture(Priority::Capture) => Priority::Capture,
                    Contest::Capture(p) => p,
                    Contest::Plunder => Priority::Plunder,
                    Contest::Loot => Priority::Medium,
                    Contest::LowOccupation => Priority::Low,
                });
                let cmd = match stage {
                    Contest::Camps => self.defend_camps(v, targets, q),
                    Contest::Capture(_) => self.capture_on_entry(v, targets),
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
                        field.anchor.filter(|&p| v.is_visible(p)).map(|p| p.index()),
                    ),
                };
                if cmd.is_some() {
                    return cmd;
                }
                // Resume the religious scan after each Low military anchor.
                if matches!(stage, Contest::LowOccupation) && field.anchor.is_some() {
                    break;
                }
                self.activation.field_orders.contest += 1;
            }
            let orders = &mut self.activation.field_orders;
            orders.floor = Some(field.priority);
            if field.priority == Priority::Formation {
                let pairs = orders.pairs.get_or_insert_with(|| {
                    field.pairs.reverse();
                    field.pairs
                });
                while let Some((primary, reinforcement)) = pairs.pop() {
                    if v.own_unit(reinforcement)
                        .is_some_and(|u| u.formation == c6_rules::MilitaryFormation::Single)
                        && v.can_merge_units(primary, reinforcement)
                    {
                        self.activation.done.push(primary);
                        return Some(Command::Unit(UnitOrder::MergeUnits {
                            primary,
                            reinforcement,
                        }));
                    }
                }
                continue;
            }
            if let Some(index) = attack_pass(field.priority)
                && let Some(plot) = field.anchor
            {
                orders.anchors[index] = Some(plot);
            }
            self.activation.volley.plan(
                v,
                Some(&field.recruits),
                field.shots,
                field.priority,
                field.anchor,
            );
            if let Some(cmd) = self.fire(v, targets, q) {
                return Some(cmd);
            }
            if attack_pass(field.priority).is_some() && field.anchor.is_some() {
                continue;
            }
            let action = field.deferred?;
            if let Some(cmd) = self.issue_deferred(v, action) {
                return Some(cmd);
            }
        }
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
                unit,
                promotion: *promotion,
            });
            return Some(Command::Movement(MovementOrder::Cancel { unit }));
        }
        if matches!(cmd, Command::Unit(UnitOrder::PromoteUnit { .. }))
            && v.own_unit(unit)?.movement.is_zero()
        {
            return None;
        }
        Some(cmd)
    }
}

// The scan is deliberately source-major. A guard cannot start a volley,
// and non-expedition shots only prune later sources after recruitment.
// Keep the first equal fallback even if a later, better volley fails
// revalidation. Never search the same source again to reconstruct it.
struct Field {
    pairs: Vec<(UnitId, UnitId)>,
    anchor: Option<PlotId>,
    shots: Vec<Shot>,
    recruits: volley::Recruitment,
    priority: Priority,
    deferred: Option<(UnitId, Command)>,
}

impl Default for Field {
    fn default() -> Self {
        Self {
            pairs: vec![],
            anchor: None,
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
        let orders = &self.activation.field_orders;
        let floor = orders.floor.unwrap_or(Priority::Assault);
        if orders.pairs.as_ref().is_some_and(|pairs| !pairs.is_empty()) {
            field.priority = Priority::Formation;
            return field;
        }
        for (id, u) in v.units_in_slot_order() {
            let spent = !self.activation.available(id);
            if spent && !attack_pass(floor).is_some_and(|i| orders.anchors[i].is_some()) {
                continue;
            }
            let def = v.rules().unit(u.kind);
            if !spent
                && !u.movement.is_zero()
                && def.flags.can_improve
                && v.player().kind == PlayerKind::Barbarian
            {
                field.improve(v, id);
            }
            let role = TacticalOrder::for_unit(v, &self.operations, id);
            let order = role.as_ref();
            // TacticalAiRecruiter skips explorers with the explorer pseudo-yield.
            // Ships assigned to explore remain tactical until they have a report.
            if !def.is_combat()
                || (def.flags.explorer
                    || v.player().kind == PlayerKind::FreeCities && def.flags.can_improve)
                    && !refuge::tactical(v, u)
                    && !minor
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

            if spent
                || u.movement.is_zero()
                    && attack_pass(floor).is_some_and(|i| orders.anchors[i].is_some())
            {
                if !self.standing.contains(id)
                    && !camps::designated(v, u)
                    && !matches!(order, Some(Garrison { .. }))
                {
                    field
                        .recruits
                        .recruit(v, targets, &self.activation.battle.plans, u, false);
                }
                continue;
            }
            if minor && floor <= Priority::Promotion {
                field.consider(id, Priority::Promotion, || {
                    self.promotion(v, u).map(|promotion| {
                        Command::Unit(UnitOrder::PromoteUnit {
                            unit: id,
                            promotion,
                        })
                    })
                });
            }
            if u.movement.is_zero() {
                continue;
            }
            if minor
                && floor <= Priority::Formation
                && orders.pairs.is_none()
                && let Some(other) = field::reinforcement(v, u)
            {
                field.pairs.push((id, other));
                field.priority = field.priority.min(Priority::Formation);
            }
            let prior = field.priority;
            self.collect_source(v, targets, u, order, &mut field);
            field.priority = prior;
        }
        field.shots.retain(|s| s.priority >= floor);
        let rank = |plot| self.activation.battle.plans.target_index(plot);
        let mut choose = |tier: Priority, plot: PlotId| {
            if tier < floor || tier > field.priority {
                return;
            }
            if let Some(index) = attack_pass(tier)
                && orders.anchors[index].is_some_and(|last| rank(plot) <= rank(last))
            {
                return;
            }
            if tier < field.priority || field.anchor.is_none_or(|p| rank(plot) < rank(p)) {
                field.priority = tier;
                field.anchor = Some(plot);
            }
        };
        for shot in &field.shots {
            if !shot.guard
                && field
                    .recruits
                    .admitted
                    .contains(&(shot.unit, shot.target_plot))
            {
                choose(shot.priority, shot.target_plot);
            }
        }
        for e in &targets.enemies {
            if let Some(tier) = self.activation.battle.plans.tier(e)
                && attack_pass(tier).is_some()
                && field.recruits.admits(e.plot)
            {
                choose(tier, e.plot);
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
        let def = v.rules().unit(u.kind);
        let Field {
            shots,
            recruits,
            priority,
            ..
        } = field;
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
                    && matches!(order,Some(Relief{home_plot,..}) if *home_plot==u.plot);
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
        }
        let guard = self.standing.contains(u.id)
            || camps::designated(v, u)
            || matches!(order, Some(Garrison { .. }));
        recruits.recruit(v, targets, &self.activation.battle.plans, u, guard);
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
