//! Homeland gets the units left after tactical recruitment.
//! Its safety pass plans against a single influence map before moving anyone.
use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;
use c6_sim::state::PlayerKind;

pub(super) fn tactical(v: &PlayerView<'_>, u: &Unit) -> bool {
    let d = v.rules().unit(u.kind);
    d.great_person
        || d.is_combat() && !d.flags.explorer && !(d.build_charges && u.charges > 0)
        || d.flags.can_create_park && v.iter_park_sites(u.id).next().is_none()
}

impl Activation {
    fn evacuations(&mut self) -> &mut Option<Vec<Evacuation>> {
        match &mut self.progress {
            Progress::Movement(batch) => &mut batch.evacuations,
            Progress::Setup(pass) | Progress::Workers { pass, .. } => &mut pass.evacuations,
            _ => unreachable!("Homeland safety pass"),
        }
    }

    pub(in crate::npc) fn homeland_recruit(&self, v: &PlayerView<'_>, u: &Unit) -> bool {
        if !self.available(u.id) || u.movement.is_zero() || self.formations.linked(u.id) {
            return false;
        }
        if let Progress::Setup(pass) | Progress::Workers { pass, .. } = &self.progress
            && let Some(plan) = &pass.settlers
        {
            return plan.roster.contains(&u.id);
        }
        let d = v.rules().unit(u.kind);
        !d.flags.spy && !d.flags.is_trader && !tactical(v, u)
    }
}

fn exposed(v: &PlayerView<'_>, u: &Unit, danger: u16) -> bool {
    if danger == 0 {
        return false;
    }
    if !v.rules().unit(u.kind).is_combat() || u.embarked {
        return true;
    }
    if u.hp < Unit::MAX_HP {
        return u.hp * 4 <= Unit::MAX_HP * 3
            || v.player().kind == PlayerKind::Barbarian
                && v.rules().unit(u.kind).domain == Domain::Sea;
    }
    v.player().kind != PlayerKind::Barbarian
        && i32::from(danger) > v.influence_strength(u.id).unwrap_or(0) + 15
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Evacuation {
    actor: PendingActor,
    from: PlotId,
    // No safety point means a barbarian fortifies in place.
    to: Option<PlotId>,
}

impl MinorSeat {
    fn refuge_orders(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Vec<Evacuation> {
        let mut used = Vec::new();
        let mut orders = Vec::new();
        let mut queries = None;
        let barbarian = v.player().kind == PlayerKind::Barbarian;
        for (unit, u) in v.units_in_slot_order() {
            let order = TacticalOrder::for_unit(v, &self.operations, unit);
            let power = if barbarian {
                // Returning messengers already run Protect Unit under their operation.
                if !matches!(order, Some(Scout { report: None, .. }))
                    || !self.activation.available(unit)
                    || u.movement.is_zero()
                {
                    continue;
                }
                &self.activation.scout_danger[..]
            } else {
                if !self.activation.homeland_recruit(v, u) || matches!(order, Some(Garrison { .. }))
                {
                    continue;
                }
                let q = queries
                    .get_or_insert_with(|| v.spatial_queries_with_scratch(std::mem::take(scratch)));
                targets.influence.get(q)
            };
            if !exposed(v, u, power[u.plot.index()]) {
                continue;
            }
            if !barbarian {
                self.development.release_worker(unit);
            }
            let to = workers::safest_plot(v, u, self.activation.stops(unit), power, &used);
            if let Some(p) = to {
                used.push(p);
            } else if !barbarian {
                continue;
            }
            orders.push(Evacuation {
                actor: PendingActor::for_unit(v, &self.operations, unit),
                from: u.plot,
                to,
            });
        }
        if let Some(q) = queries {
            *scratch = q.into_scratch(None);
        }
        orders.reverse();
        orders
    }

    pub(in crate::npc) fn opening_orders(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if self.activation.homeland_pass().settlers.is_none() {
            if !v.player().cities.is_empty() {
                return None;
            }
            self.operations.clear();
        }
        if let Some(cmd) = self
            .activation
            .settle(v, rng, scratch)
            .or_else(|| self.homeland_action(v, targets, scratch))
        {
            return Some(cmd);
        }
        None
    }

    pub(in crate::npc) fn recruit_homeland(&mut self, v: &PlayerView<'_>) -> Option<Command> {
        // Control::RecruitUnits chooses the entire roster before the
        // first ExitFormation. A command can interrupt the detachments,
        // but cannot insert a replacement into the original unit list.
        if self.activation.homeland_pass().settlers.is_none() {
            let roster = v
                .units_in_slot_order()
                .filter_map(|(id, u)| {
                    (self.activation.homeland_recruit(v, u) && !self.defense_reserved(v, id))
                        .then_some(id)
                })
                .collect();
            self.activation.homeland_pass().settlers =
                Some(crate::npc::settlement::Plan::new(roster));
        }
        let plan = self.activation.homeland_pass().settlers.as_mut()?;
        while let Some(&unit) = plan.roster.get(plan.next_recruit) {
            let previous = &plan.roster[..plan.next_recruit];
            plan.next_recruit += 1;
            if v.own_unit(unit).is_some_and(|u| u.escort.is_some())
                && v.formation_members(unit)
                    .into_iter()
                    .flatten()
                    .any(|other| {
                        other != unit
                            && (previous.contains(&other)
                                || v.own_unit(other).is_some_and(|member| tactical(v, member))
                                || matches!(
                                    TacticalOrder::for_unit(v, &self.operations, other),
                                    Some(Garrison { .. } | Relief { .. } | CityAssault(_))
                                ))
                    })
            {
                return Some(Command::Movement(MovementOrder::BreakEscort { unit }));
            }
        }
        None
    }

    pub(super) fn safety_move(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if self.activation.evacuations().is_none() {
            *self.activation.evacuations() = Some(self.refuge_orders(v, targets, scratch));
        }
        while let Some(Evacuation { actor, from, to }) =
            self.activation.evacuations().as_mut()?.pop()
        {
            let unit = actor.id;
            let Some(u) = v.own_unit(unit) else { continue };
            if !self.activation.available(unit)
                || u.movement.is_zero()
                || v.player().kind != PlayerKind::Barbarian
                    && !self.activation.homeland_recruit(v, u)
                || u.plot != from
                || actor != PendingActor::for_unit(v, &self.operations, unit)
            {
                continue;
            }
            let Some(to) = to else {
                self.activation.done.push(unit);
                if u.standing_order != StandingOrder::Fortify && v.can_fortify(unit) {
                    return Some(Command::Movement(MovementOrder::FortifyUnit { unit }));
                }
                continue;
            };
            let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
            let cmd = q
                .ordered(unit, to, MovePolicy::MOVE, None)
                .and_then(|path| movement(v, u, path));
            *scratch = q.into_scratch(None);
            if let Some(cmd) = cmd {
                self.activation.done.push(unit);
                return Some(cmd);
            }
        }
        None
    }

    pub(in crate::npc) fn homeland_action(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if let Some(cmd) = self.safety_move(v, targets, scratch) {
            return Some(cmd);
        }
        for (unit, u) in v.units_in_slot_order() {
            if u.can_promote()
                && !u.has_pending_operation()
                && self.activation.homeland_recruit(v, u)
                && let Some(promotion) = self.promotion(v, u)
            {
                self.activation.done.push(unit);
                return Some(Command::Unit(UnitOrder::PromoteUnit { unit, promotion }));
            }
        }
        if self.activation.phase() != crate::npc::ActivationPhase::Setup
            && let Some(cmd) = self
                .development
                .choose_worker(&mut self.activation, v, scratch)
        {
            return Some(cmd);
        }
        if let Some(cmd) = self
            .development
            .outside_order(&mut self.activation, v, scratch)
        {
            return Some(cmd);
        }
        for (unit, u) in v.units_in_slot_order() {
            if self.activation.homeland_recruit(v, u)
                && !matches!(
                    TacticalOrder::for_unit(v, &self.operations, unit),
                    Some(Garrison { .. })
                )
            {
                self.activation.done.push(unit);
                if !u.is_on_alert() && u.standing_order != StandingOrder::Skip && v.can_skip(unit) {
                    return Some(Command::Movement(MovementOrder::SkipUnit { unit }));
                }
            }
        }
        None
    }
}
