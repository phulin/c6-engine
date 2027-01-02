use super::*;
use crate::state::Unit;
use crate::state::UnitOrders;
use crate::state::world_mut::UnitGrants;
use c6_core::UnitKind;
use c6_core::{MovementPoints, PromotionKind};
use c6_rules::MilitaryFormation;
impl WorldMut<'_> {
    fn unit_stats_changed(&mut self, id: UnitId) {
        if let Some(p) = self
            .state
            .units
            .get(id)
            .map(|u| u.plot)
            .filter(|p| p.is_some())
        {
            self.state.touch_plot(p);
        }
    }

    pub fn set_unit_hp(&mut self, id: UnitId, hp: i16) {
        let hp = hp.clamp(0, Unit::MAX_HP);
        let Some((old, plot, order)) = self.state.units.get(id).map(|u| (u.hp, u.plot, u.orders))
        else {
            return;
        };
        self.state.units.get_mut(id).unwrap().hp = hp;
        if (old > 0) != (hp > 0) {
            self.state.garrison_changed(plot);
        }
        if old != hp && plot.is_some() {
            self.state.touch_plot(plot);
        }
        if hp >= Unit::MAX_HP
            && matches!(
                order,
                UnitOrders {
                    operation: Some(crate::state::Operation::Active(
                        crate::state::UnitOperation::Heal
                    )),
                    ..
                } | UnitOrders {
                    operation: Some(crate::state::Operation::Held(
                        crate::state::UnitOperation::Heal
                    )),
                    ..
                }
            )
        {
            self.set_unit_orders(id, UnitOrders::IDLE);
            if !self.state.waypoints.is_empty() {
                for other in self.state.escort_group(id).others(id) {
                    self.take_waypoints(other);
                }
            }
        }
    }
    pub fn damage_unit(&mut self, id: UnitId, amount: i16) -> i16 {
        let Some(hp) = self
            .state
            .units
            .get(id)
            .map(|u| u.hp.saturating_sub(amount))
        else {
            return 0;
        };
        self.set_unit_hp(id, hp);
        self.unit(id).hp
    }
    pub fn heal_unit(&mut self, id: UnitId, amount: i16) {
        self.damage_unit(id, -amount);
    }

    pub fn set_unit_movement(&mut self, id: UnitId, value: MovementPoints) {
        if let Some(u) = self.state.units.get_mut(id) {
            if u.movement != value
                && let Some(g) = self.state.unit_grants.get_mut(id.index())
            {
                g.pending_sea_domain = false;
            }
            u.movement = value;
        }
    }

    // Placement and InitUnit set embarkation before movement is debited.
    // The formation retains its land domain until SyncMovesRemaining,
    // including when a displacement costs no moves (Windows 73, 1414872).
    pub(crate) fn embark_before_move_sync(&mut self, id: UnitId) {
        self.set_unit_embarked(id, true);
        self.grants(id).unwrap().pending_sea_domain = true;
    }

    pub fn begin_unit_turn(
        &mut self,
        id: UnitId,
        movement: MovementPoints,
        attacks: u8,
        eligible_to_heal: bool,
    ) {
        if let Some(u) = self.state.units.get_mut(id) {
            if let Some(g) = self.state.unit_grants.get_mut(id.index()) {
                g.pending_sea_domain = false;
                g.move_issued_this_turn = false;
            }
            u.movement = movement;
            u.movement_start = movement;
            u.has_moved = false;
            u.moved_into_zoc = false;
            u.acted_this_turn = false;
            u.attacks_remaining = attacks;
            u.eligible_to_heal = eligible_to_heal;
        }
    }
    pub fn finish_unit_air_action(&mut self, id: UnitId, eligible_to_heal: bool) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.eligible_to_heal = eligible_to_heal;
            u.acted_this_turn = true;
            u.movement = MovementPoints::ZERO;
            u.has_moved = true;
        }
        self.set_unit_orders(id, UnitOrders::IDLE);
    }
    pub fn finish_unit_approach(
        &mut self,
        id: UnitId,
        cost: MovementPoints,
        eligible_to_heal: bool,
    ) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.eligible_to_heal = eligible_to_heal;
            u.acted_this_turn = true;
            u.movement = u.movement.spend(cost);
            u.has_moved |= u.movement < u.movement_start;
        }
    }
    pub fn finish_city_transfer(&mut self, id: UnitId) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.movement = MovementPoints::ZERO;
            u.has_moved = true;
            u.acted_this_turn = true;
            u.fortified_turns = 0;
        }
        self.set_unit_embarked(id, false);
    }
    pub fn finish_trade_route_step(&mut self, id: UnitId, fortification: u8, embarked: bool) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.movement = MovementPoints::ZERO;
            u.has_moved = true;
            u.fortified_turns = fortification;
            u.acted_this_turn = true;
        }
        self.set_unit_embarked(id, embarked);
    }
    pub fn finish_unit_step(
        &mut self,
        id: UnitId,
        cost: MovementPoints,
        fortification: u8,
        triggers_zoc: bool,
        charge_formation: bool,
        exhaust: bool,
    ) {
        if let Some(u) = self.state.units.get_mut(id) {
            if u.embarked
                && let Some(g) = self.state.unit_grants.get_mut(id.index())
            {
                g.pending_sea_domain = false;
            }
            u.moved_into_zoc = triggers_zoc && charge_formation;
            if exhaust || cost >= u.movement {
                u.movement = MovementPoints::ZERO;
            } else {
                u.movement = u.movement.spend(cost);
            }
            u.has_moved = true;
            u.acted_this_turn = true;
            u.fortified_turns = fortification;
        }
    }
    pub fn set_unit_movement_start(&mut self, id: UnitId, value: MovementPoints) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.movement_start = value;
        }
    }
    pub fn reset_unit_movement(&mut self, id: UnitId) {
        let u = self.unit(id);
        let eligible = crate::engine::healing::on_restore(self.state(), u);
        self.set_unit_movement(id, crate::movement::individual_movement(self.state(), u));
        self.set_unit_eligible_to_heal(id, eligible);
    }
    pub fn set_unit_has_moved(&mut self, id: UnitId, value: bool) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.has_moved = value;
        }
    }
    pub fn set_unit_acted(&mut self, id: UnitId, value: bool) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.acted_this_turn = value;
        }
    }
    pub fn set_unit_attacks_remaining(&mut self, id: UnitId, value: u8) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.attacks_remaining = value;
        }
    }
    pub fn set_unit_eligible_to_heal(&mut self, id: UnitId, value: bool) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.eligible_to_heal = value;
        }
    }
    pub fn set_unit_moved_into_zoc(&mut self, id: UnitId, value: bool) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.moved_into_zoc = value;
        }
    }
    pub fn set_unit_fortified_turns(&mut self, id: UnitId, value: u8) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.fortified_turns = value;
            if value >= crate::state::Unit::MAX_FORTIFY_TURNS
                && u.orders == UnitOrders::active(crate::state::UnitOperation::Fortify)
            {
                u.orders = UnitOrders::SENTRY;
            }
        }
    }

    pub fn set_unit_orders(&mut self, id: UnitId, order: UnitOrders) {
        let Some(old) = self.state.units.get(id).map(|u| u.orders) else {
            return;
        };
        let order = if order == UnitOrders::active(crate::state::UnitOperation::Fortify)
            && self.unit(id).fortified_turns >= crate::state::Unit::MAX_FORTIFY_TURNS
        {
            UnitOrders::SENTRY
        } else {
            order
        };
        if old == order {
            return;
        }
        let u = self.state.units.get_mut(id).unwrap();
        u.orders = order;
        self.unit_stats_changed(id);
        if old.kind() != order.kind() {
            if matches!(
                order.kind(),
                Some(crate::state::UnitOperation::MoveTo { .. })
            ) {
                self.grants(id).unwrap().move_issued_this_turn = true;
            }
            if order.kind() != Some(crate::state::UnitOperation::Teleport) {
                self.discard_teleports(id);
            }
            if !self.state.waypoints.is_empty() {
                self.take_waypoints(id);
            }
        }
    }
    pub fn rest_repair_unit(&mut self, id: UnitId) {
        let Some(movement) = self.state.units.get(id).map(|u| u.movement) else {
            return;
        };
        if movement.is_zero() {
            self.set_unit_orders(
                id,
                UnitOrders::held(crate::state::UnitOperation::RestRepair),
            )
        } else {
            self.set_unit_movement(id, MovementPoints::ZERO);
            self.set_unit_orders(
                id,
                UnitOrders::active(crate::state::UnitOperation::RestRepair),
            );
        }
    }
    pub fn set_unit_alert(&mut self, id: UnitId) {
        let Some(u) = self.state.units.get(id).copied() else {
            return;
        };
        let order = if u.movement.is_zero() {
            UnitOrders::held(crate::state::UnitOperation::Alert)
        } else if !crate::movement::orders::defensible(self.state.rules(), &u) {
            UnitOrders::active(crate::state::UnitOperation::Alert)
        } else if u.fortified_turns < Unit::MAX_FORTIFY_TURNS {
            self.set_unit_fortified_turns(id, u.fortified_turns + 1);
            UnitOrders::active(crate::state::UnitOperation::Alert)
        } else {
            UnitOrders::ALERT_SENTRY
        };
        self.set_unit_orders(id, order);
    }
    pub fn continue_unit_alert(&mut self, id: UnitId, wake: bool) {
        if !wake
            || self
                .state
                .units
                .get(id)
                .is_some_and(|u| u.orders == UnitOrders::active(crate::state::UnitOperation::Alert))
        {
            self.set_unit_alert(id);
        }
        if wake {
            self.set_unit_orders(id, UnitOrders::IDLE);
        }
    }

    pub fn set_unit_charges(&mut self, id: UnitId, value: u8) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.charges = value;
        }
    }
    pub fn spend_unit_charge(&mut self, id: UnitId) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.charges = u.charges.saturating_sub(1);
        }
    }
    pub fn set_unit_xp(&mut self, id: UnitId, value: u16) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.xp = value;
        }
    }
    pub fn award_unit_xp(&mut self, id: UnitId, amount: u16) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.xp = u.xp.saturating_add(amount);
        }
    }
    pub fn set_unit_xp_to_next_level(&mut self, id: UnitId) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.xp = u.xp_for_next_level();
        }
    }
    pub fn set_unit_level(&mut self, id: UnitId, value: u8) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.level = value;
        }
    }
    pub fn set_unit_formation(&mut self, id: UnitId, value: MilitaryFormation) {
        let Some(u) = self.state.units.get_mut(id) else {
            return;
        };
        if u.formation == value {
            return;
        }
        u.formation = value;
        self.state.formation_changed(id);
        self.unit_stats_changed(id);
    }
    pub fn set_unit_embarked(&mut self, id: UnitId, value: bool) {
        let Some(u) = self.state.units.get_mut(id) else {
            return;
        };
        if u.embarked == value {
            return;
        }
        u.embarked = value;
        self.unit_stats_changed(id);
        visibility::units::stats_changed(self, id);
    }
    pub fn replace_unit_kind(&mut self, id: UnitId, value: UnitKind) {
        let Some(u) = self.state.units.get_mut(id) else {
            return;
        };
        if u.kind == value {
            return;
        }
        u.kind = value;
        self.unit_stats_changed(id);
        self.state.unit_tables(id);
        self.state.include_movement_class(id);
        visibility::units::stats_changed(self, id);
    }
    pub fn set_unit_religion(&mut self, id: UnitId, value: Option<c6_core::ReligionId>) {
        let Some(u) = self.state.units.get_mut(id) else {
            return;
        };
        if u.religion == value {
            return;
        }
        u.religion = value;
        self.unit_stats_changed(id);
    }
    pub fn set_unit_tribe(&mut self, id: UnitId, value: Option<c6_core::TribeId>) {
        let old = self.state.units.get(id).and_then(|u| u.tribe);
        if old == value {
            return;
        }
        if let Some(old) = old {
            self.leave_tribe(old, id);
        }
        if let Some(u) = self.state.units.get_mut(id) {
            u.tribe = value;
        }
    }
    pub fn grant_unit_promotion(&mut self, id: UnitId, index: usize) {
        let Some(u) = self.state.units.get_mut(id) else {
            return;
        };
        if u.promotions.insert(index) {
            self.state.unit_promoted(id, index);
            self.unit_stats_changed(id);
            self.state.include_movement_class(id);
            visibility::units::stats_changed(self, id);
        }
    }
    pub fn clear_unit_promotions(&mut self, id: UnitId) {
        let Some(u) = self.state.units.get_mut(id) else {
            return;
        };
        if u.promotions.count() > 0 {
            u.promotions = Default::default();
            self.state.unit_tables(id);
            self.unit_stats_changed(id);
            self.state.include_movement_class(id);
            visibility::units::stats_changed(self, id);
        }
    }
    pub fn set_unit_promotion_choices(&mut self, id: UnitId, value: Option<[PromotionKind; 3]>) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.promotion_choices = value;
        }
    }
    pub fn set_unit_fuel_penalty(&mut self, id: UnitId, value: i32) {
        if let Some(u) = self.state.units.get_mut(id) {
            u.fuel_penalty = value;
        }
    }
    pub fn set_unit_escort(&mut self, id: UnitId, value: Option<c6_core::EscortId>) {
        let Some(u) = self.state.units.get_mut(id) else {
            return;
        };
        if u.escort == value {
            return;
        }
        u.escort = value;
        self.unit_stats_changed(id);
    }

    pub fn set_unit_training(&mut self, id: UnitId, value: c6_rules::training::TrainingFlags) {
        let Some(g) = self.grants(id) else {
            return;
        };
        let old = std::mem::replace(&mut g.training, value);
        if old == value {
            return;
        }
        let guidance = c6_rules::training::Training::GuruGuidance;
        if old.has(guidance) != value.has(guidance) {
            self.state
                .guidance_changed(self.unit(id).owner, value.has(guidance));
        }
        self.state.unit_effects_mut(id).training_changed(old, value);
        self.state.include_movement_class(id);
    }
    pub fn add_unit_training(&mut self, id: UnitId, value: c6_rules::training::Training) {
        let mut next = self.state.unit_grants(id).training;
        next.insert(value);
        self.set_unit_training(id, next);
    }
    pub fn train_unit(&mut self, id: UnitId, value: c6_rules::training::Training, kind: UnitKind) {
        let mut next = self.state.unit_grants(id).training;
        next.train(value, self.state.rules().unit(kind));
        self.set_unit_training(id, next);
    }
    pub fn merge_unit_training(&mut self, id: UnitId, value: c6_rules::training::TrainingFlags) {
        let mut next = self.state.unit_grants(id).training;
        next.merge(value);
        self.set_unit_training(id, next);
    }
    pub fn set_unit_sea_movement(&mut self, id: UnitId, value: i32) {
        let Some(g) = self.grants(id) else {
            return;
        };
        let old = std::mem::replace(&mut g.sea_movement, value);
        if old != value {
            self.state.unit_effects_mut(id).add_movement(value - old);
        }
    }
    pub fn add_unit_sea_movement(&mut self, id: UnitId, value: i32) {
        self.set_unit_sea_movement(id, self.state.unit_grants(id).sea_movement + value);
    }
    pub fn set_unit_experience_percent(&mut self, id: UnitId, value: i32) {
        let Some(g) = self.grants(id) else {
            return;
        };
        let old = std::mem::replace(&mut g.experience_percent, value);
        if old != value {
            self.state
                .unit_effects_mut(id)
                .change_experience(old, value);
        }
    }
    pub fn set_unit_ignore_resource_maintenance(&mut self, id: UnitId, value: bool) {
        let Some(g) = self.grants(id) else {
            return;
        };
        g.ignore_resource_maintenance = value;
    }
    pub fn set_unit_concealment_forfeited(&mut self, id: UnitId, value: bool) {
        let Some(g) = self.grants(id) else {
            return;
        };
        if g.concealment_forfeited != value {
            g.concealment_forfeited = value;
            self.refresh_sight(self.unit(id).owner);
        }
    }
    pub fn set_unit_stored_promotions(&mut self, id: UnitId, value: u8) {
        let Some(g) = self.grants(id) else {
            return;
        };
        g.stored_promotions = value;
    }
    pub fn spend_stored_unit_promotion(&mut self, id: UnitId) {
        let Some(g) = self.grants(id) else {
            return;
        };
        g.stored_promotions = g.stored_promotions.saturating_sub(1);
    }
    pub fn set_unit_deferred_charges(&mut self, id: UnitId, value: u8) {
        let Some(g) = self.grants(id) else {
            return;
        };
        g.deferred_charges = value;
    }

    pub(super) fn grants(&mut self, id: UnitId) -> Option<&mut UnitGrants> {
        self.state.units.get(id)?;
        let table = &mut self.state.unit_grants;
        if table.len() <= id.index() {
            table.resize(id.index() + 1, UnitGrants::default());
        }
        Some(&mut table[id.index()])
    }
}
