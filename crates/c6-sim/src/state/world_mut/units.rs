//! Placement and removal of units in both the world and the owner roster.
use super::{Base, WorldMut};
use crate::state::{Unit, UnitTurnEnd};
use c6_core::{EntityId, PlayerId, PlotId, UnitId};

impl WorldMut<'_> {
    pub fn spawn_unit(&mut self, unit: Unit) -> UnitId {
        self.spawn_recruit(unit, false)
    }

    /// A tribe scout observes the plots revealed by its very first placement.
    pub(crate) fn spawn_recruit(&mut self, unit: Unit, scout: bool) -> UnitId {
        self.operation(|this| {
            let def = this.rules.unit(unit.kind);
            this.state.placements.register(def.layer_mask());
            let id = this.insert_unit(unit, scout);
            // GDR_VETERAN_NAME sets the level once. It neither grants XP nor
            // emits a promotion-earned signal.
            if def.flags.ability_tags.matches(c6_rules::AbilityTags::ROBOT) {
                this.edit_unit(id, |u| u.level = u.level.saturating_add(2));
            }
            id
        })
    }

    /// An ownership replacement can fail validation after initialization.
    /// It occupies a roster slot until killed, but never enters a map layer.
    pub fn spawn_unplaced(&mut self, mut unit: Unit) -> UnitId {
        unit.plot = PlotId::NONE;
        self.insert_unit(unit, false)
    }

    fn insert_unit(&mut self, mut unit: Unit, scout: bool) -> UnitId {
        self.operation(|this| {
            let id = UnitId::from_index(this.state.units.slot_count());
            unit.id = id;
            let owner = unit.owner;
            let plot = unit.plot;
            let inserted = this.state.units.insert(unit);
            debug_assert_eq!(id, inserted);
            if let Some(p) = this.state.players.get_mut(owner) {
                p.attach_unit(id);
                this.state.had_units.insert(owner.index());
            }
            this.state.changed(super::Change::Kind(id));
            if plot.is_some() {
                this.state.placements.arrive(id);
                this.unit_placed(id, None, plot, scout);
            }
            id
        })
    }

    /// Only new replacement units carry capture provenance.
    pub fn record_capture(&mut self, id: UnitId, previous: PlayerId) {
        if self.state.units.get(id).is_some() {
            self.state.placements.captured_from.push((id, previous));
        }
    }

    pub fn move_unit(&mut self, id: UnitId, to: PlotId) {
        self.operation(|this| {
            this.break_escort(id);
            this.move_one(id, to);
        })
    }

    /// Place just this member, preserving the formation even if the
    /// other members stay at the old location.
    pub fn move_one(&mut self, id: UnitId, to: PlotId) {
        self.place_member(id, to, false);
    }

    // An explicit Placement::Set removes and appends even a member
    // already at the destination of a partially displaced formation.
    pub(super) fn place_member(&mut self, id: UnitId, to: PlotId, explicit: bool) {
        self.operation(|this| {
            let (owner, from, tribe) = {
                let u = this.state.units.get_mut(id).expect("live unit");
                let from = u.plot;
                u.plot = to;
                (u.owner, from, u.tribe)
            };
            if this.state.units.get(id).unwrap().escort.is_some() {
                for member in this.state.escort_group(id).members() {
                    this.set_formation_plot(member, to);
                }
            } else if !this.state.displaced.is_empty() {
                this.clear_displacement(id);
            }
            if explicit || from != to {
                if from != to && !this.state.waypoints.is_empty() {
                    this.take_waypoints(id);
                    // A friendly unit leaving the goal prompts a waiting civilian
                    // to reconsider its approach during closing automation
                    // (Standard 44, 221295 and 221344).
                    this.state.waypoints.retain(|(unit, steps)| {
                        if steps.first().is_some_and(|step| step.plot == from)
                            && this
                                .state
                                .units
                                .get(*unit)
                                .is_some_and(|u| u.owner == owner && u.avoid_capture)
                        {
                            return false;
                        }
                        true
                    });
                }
                this.state.placements.arrive(id);
                // Resolve the scout role while its tribe still owns this unit.
                let scout = tribe
                    .and_then(|t| this.state.tribes.get(t.index()))
                    .is_some_and(|t| t.scout == id);
                this.unit_placed(id, Some(from), to, scout);
            }
        })
    }

    /// Mutate transient unit fields (HP, movement, attacks, orders) without changing plot/owner.
    #[inline]
    pub fn edit_unit(&mut self, id: UnitId, f: impl FnOnce(&mut Unit)) {
        self.operation(|this| {
        if let Some(u) = this.state.units.get_mut(id) {
            let old_plot = u.plot;
            let old_owner = u.owner;
            let old_kind = u.kind;
            let old_hp = u.hp;
            let embarked = u.embarked;
            let old_order = u.standing_order;
            let old_promotions = u.promotions;
            let religion = u.religion;
            let formation = (u.formation, u.escort);

            f(u);
            if u.avoid_capture
                && !matches!(
                    u.standing_order,
                    crate::state::StandingOrder::MoveTo { .. }
                        | crate::state::StandingOrder::QueuedMoveTo { .. }
                        | crate::state::StandingOrder::HeldMoveTo { .. }
                )
            {
                u.avoid_capture = false;
            }
            let cleared_heal = u.hp >= Unit::MAX_HP
                && matches!(
                    u.standing_order,
                    crate::state::StandingOrder::FortifyUntilHealed
                        | crate::state::StandingOrder::HeldHeal
                );
            if cleared_heal {
                u.standing_order = crate::state::StandingOrder::None;
            }
            let sight_changed =
                embarked != u.embarked || old_kind != u.kind || old_promotions != u.promotions;
            debug_assert_eq!(u.plot, old_plot, "use WorldMut::move_unit to change plot");
            debug_assert_eq!(
                u.owner, old_owner,
                "use WorldMut::transfer_unit to change owner"
            );
            let kind_changed = u.kind != old_kind;
            let new_order = u.standing_order;
            if old_plot.is_some()
                && (sight_changed
                    || formation != (u.formation, u.escort)
                    || religion != u.religion
                    || u.hp != old_hp
                    || old_order != new_order)
            {
                this.state.changed(super::Change::UnitStats(old_plot));
            }

            if kind_changed { this.state.changed(super::Change::Kind(id)); this.settle(); }
            if sight_changed {
                this.refresh_sight(old_owner);
            }
            // SetDamage clears the entire Heal queue and the shared path.
            // Linked units keep their destinations, but must replan.
            if cleared_heal && !this.state.waypoints.is_empty() {
                for other in this.state.escort_group(id).others(id) {
                    this.take_waypoints(other);
                }
            }
            if old_order != new_order && !this.state.teleports.is_empty() {
                use crate::state::StandingOrder::*;
                if !matches!(
                    (old_order, new_order),
                    (_, Teleport | HeldTeleport)
                        | (HeldExplore, AutomateExploration)
                        | (HeldMoveTo { .. }, QueuedMoveTo { .. })
                        | (HeldMoveTo { .. } | QueuedMoveTo { .. }, MoveTo { .. })
                        | (HeldHeal, FortifyUntilHealed)
                        | (Alert, AlertSentry)
                ) {
                    this.discard_teleports(id);
                }
            }
            if old_order != new_order
                && !this.state.waypoints.is_empty()
                && !matches!((old_order,new_order),
                    (crate::state::StandingOrder::HeldMoveTo{destination:a,..} | crate::state::StandingOrder::QueuedMoveTo{destination:a,..},
                     crate::state::StandingOrder::MoveTo{destination:b,..} | crate::state::StandingOrder::QueuedMoveTo{destination:b,..}) if a==b)
            {
                this.take_waypoints(id);
            }
        }
    })
    }

    pub fn transfer_unit(&mut self, id: UnitId, new_owner: PlayerId) {
        self.operation(|this| {
            this.break_escort(id);
            this.clear_displacement(id);
            let prior = *this.state.units.get(id).expect("live unit");
            let (old_owner, plot, tribe) = {
                let u = this.state.units.get_mut(id).expect("live unit");
                let old = u.owner;
                let tribe = if old != new_owner {
                    u.tribe.take()
                } else {
                    None
                };
                if old != new_owner {
                    if u.has_pending_operation() {
                        u.standing_order = crate::state::StandingOrder::None;
                    }
                    u.moved_into_zoc = false;
                }
                u.owner = new_owner;
                (old, u.plot, tribe)
            };
            if let Some(tribe) = tribe {
                this.leave_tribe(tribe, id);
            }
            if old_owner != new_owner {
                this.discard_teleports(id);
                this.detach_levy(id);
                this.forget_capture(id);
                this.clear_unit_grants(id);
                this.take_waypoints(id);
                this.destroy_base(Base::Carrier(id));
                if let Some(old_p) = this.state.players.get_mut(old_owner) {
                    old_p.detach_unit(id, None);
                    old_p.tourism.bands.retain(|b| b.unit != id);
                }
                if let Some(new_p) = this.state.players.get_mut(new_owner) {
                    new_p.attach_unit(id);
                    this.state.had_units.insert(new_owner.index());
                }
                // Transfer keeps the slot alive. Remove it from the old stack
                // before sight callbacks can query the intermediate position.
                this.state.derived();
                this.state.changed(super::Change::Unit {
                    id,
                    from: Some(plot),
                    to: None,
                });
                this.state.changed(super::Change::Kind(id));
                this.unit_removed(prior);
                this.state.placements.arrive(id);
                this.unit_placed(id, None, plot, false);
            }
        })
    }

    /// Immediate destruction, including the voluntary Delete command.
    pub fn remove_unit(&mut self, id: UnitId) -> Option<Unit> {
        self.operation(|this| {
            let unit = this.remove_from_play(id, false)?;
            this.detach_levy(id);
            Some(unit)
        })
    }

    pub fn delay_unit_death(&mut self, id: UnitId) -> Option<Unit> {
        self.operation(|this| {
            let unit = this.remove_for_replacement(id)?;
            this.detach_levy(id);
            Some(unit)
        })
    }

    pub fn finish_unit_turn(&mut self, pass: UnitTurnEnd) {
        let player = pass.owner;
        if let Some(p) = self.state.players.get_mut(player)
            && pass.finish(p)
        {}
    }

    /// Only a same-owner upgrade carries a levy contract to the new ID.
    pub fn remove_for_replacement(&mut self, id: UnitId) -> Option<Unit> {
        self.remove_from_play(id, true)
    }

    fn remove_from_play(&mut self, id: UnitId, delayed: bool) -> Option<Unit> {
        self.operation(|this| {
            this.break_escort(id);
            this.clear_displacement(id);
            let unit = this.state.units.remove(id)?;
            this.state.changed(super::Change::Unit {
                id,
                from: Some(unit.plot),
                to: None,
            });

            let pending = delayed.then(|| {
                (
                    &unit,
                    this.state.unit_grants(id).ignore_resource_maintenance,
                )
            });
            this.clear_unit_grants(id);
            this.release_archaeologist(id);
            this.forget_capture(id);
            this.state
                .placements
                .captured_from
                .retain(|(u, _)| *u != id);
            // Plunder, disbanding and destruction all end the Trader's route.
            let route = this
                .state
                .trade_routes
                .iter()
                .find_map(|(rid, r)| (r.trader_unit == id).then_some(rid));
            if let Some(rid) = route {
                this.remove_trade_route(rid);
            }
            if let Some(tribe) = unit.tribe {
                this.leave_tribe(tribe, id);
            }
            this.take_waypoints(id);
            this.discard_teleports(id);
            if !this.state.flights.is_empty() {
                this.state.flights.retain(|f| f.unit != id);
                this.destroy_base(Base::Carrier(id));
            }
            if let Some(p) = this.state.players.get_mut(unit.owner) {
                if p.center_arrival == id {
                    p.center_arrival = UnitId::NONE;
                }
                p.detach_unit(id, pending);
                p.tourism.bands.retain(|b| b.unit != id);
            }
            if unit.plot.is_some() {
                this.unit_removed(unit);
            }
            Some(unit)
        })
    }
}
