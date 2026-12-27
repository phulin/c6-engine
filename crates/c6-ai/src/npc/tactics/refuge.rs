//! City-state Homeland gets the units left after tactical recruitment.
//! Its safety pass plans against a single influence map before moving anyone.
use super::*;

pub(super) fn tactical(v: &PlayerView<'_>, u: &Unit) -> bool {
    let d = v.rules().unit(u.kind);
    d.great_person
        || d.is_combat() && !d.flags.explorer && !(d.build_charges && u.charges > 0)
        || d.flags.can_create_park && v.iter_park_sites(u.id).next().is_none()
}

impl Activation {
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
        return u.hp * 4 <= Unit::MAX_HP * 3;
    }
    i32::from(danger) > v.influence_strength(u.id).unwrap_or(0) + 15
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Evacuation {
    unit: UnitId,
    from: PlotId,
    to: PlotId,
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
        for (unit, u) in v.units_in_slot_order() {
            if !self.activation.homeland_recruit(v, u)
                || matches!(
                    TacticalOrder::for_unit(v, &self.operations, unit),
                    Some(Garrison { .. })
                )
            {
                continue;
            }
            let q = queries
                .get_or_insert_with(|| v.spatial_queries_with_scratch(std::mem::take(scratch)));
            let power = targets.influence.get(q);
            if !exposed(v, u, power[u.plot.index()]) {
                continue;
            }
            self.development.release_worker(unit);
            if let Some(to) = workers::safest_plot(v, u, q, power, &used) {
                orders.push(Evacuation {
                    unit,
                    from: u.plot,
                    to,
                });
                used.push(to);
            }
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
        rng: &mut Rng,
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
        // Control::Manager::RecruitUnits exits a formation when another
        // member already has a controller. Recruit before sampling safety,
        // so a civilian never drags a tactical guard along its work route.
        if self.activation.homeland_pass().settlers.is_none()
            && let Some((unit, _)) = v.units_in_slot_order().find(|(id, u)| {
                u.escort.is_some()
                    && self.activation.homeland_recruit(v, u)
                    && !self.defense_reserved(v, *id)
                    && v.formation_members(*id).into_iter().flatten().any(|other| {
                        other != *id
                            && (v.own_unit(other).is_some_and(|member| tactical(v, member))
                                || matches!(
                                    TacticalOrder::for_unit(v, &self.operations, other),
                                    Some(Garrison { .. } | Relief { .. })
                                ))
                    })
            })
        {
            return Some(Command::Movement(MovementOrder::BreakEscort { unit }));
        }
        None
    }

    pub(in crate::npc) fn homeland_action(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if self.activation.homeland_pass().evacuations.is_none() {
            self.activation.homeland_pass().evacuations =
                Some(self.refuge_orders(v, targets, scratch));
        }
        while let Some(Evacuation { unit, from, to }) =
            self.activation.homeland_pass().evacuations.as_mut()?.pop()
        {
            let Some(u) = v.own_unit(unit) else { continue };
            if !self.activation.available(unit) || u.movement.is_zero() || u.plot != from {
                continue;
            }
            let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
            q.reach(unit, 1);
            let cmd = q
                .take_path_to(unit, to)
                .and_then(|path| movement(v, u, path));
            *scratch = q.into_scratch(None);
            if let Some(cmd) = cmd {
                self.activation.done.push(unit);
                return Some(cmd);
            }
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
