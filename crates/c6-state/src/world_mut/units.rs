//! Placement and removal of units in both the world and the owner roster.
use super::{Base, Delta, WorldMut};
use crate::{Unit, UnitTurnEnd};
use c6_core::{EntityId, PlayerId, PlotId, UnitId};

impl WorldMut<'_> {
    /// Stock scenario setup. Simulations pass their compiled rules explicitly.
    pub fn spawn_unit(&mut self, unit: Unit) -> UnitId {
        self.spawn_placed(c6_rules::stock_rules().0, unit)
    }

    pub fn spawn_placed(&mut self, rules: &c6_rules::CompiledRules, unit: Unit) -> UnitId {
        let def = rules.unit(unit.kind);
        self.state.placements.register(def.layer_mask());
        let id = self.insert_unit(unit);
        // GDR_VETERAN_NAME sets the level once. It neither grants XP nor
        // emits a promotion-earned signal.
        if def.flags.ability_tags.matches(c6_rules::AbilityTags::ROBOT) {
            self.edit_unit(id, |u| u.level = u.level.saturating_add(2));
        }
        id
    }

    /// An ownership replacement can fail validation after initialization.
    /// It occupies a roster slot until killed, but never enters a map layer.
    pub fn spawn_unplaced(&mut self, mut unit: Unit) -> UnitId {
        unit.plot = PlotId::NONE;
        self.insert_unit(unit)
    }

    fn insert_unit(&mut self, mut unit: Unit) -> UnitId {
        let id = UnitId::from_index(self.state.units.slot_count());
        unit.id = id;
        let owner = unit.owner;
        let plot = unit.plot;
        let inserted = self.state.units.insert(unit);
        debug_assert_eq!(id, inserted);
        if let Some(p) = self.state.players.get_mut(owner) {
            p.attach_unit(id);
            self.state.had_units.insert(owner.index());
        }
        if plot.is_some() {
            self.state.placements.arrive(id);
            self.deltas.push(Delta::UnitSpawned {
                id,
                owner,
                plot,
                tribe: unit.tribe,
            });
        } else {
            self.deltas.push(Delta::PlayerChanged { player: owner });
        }
        id
    }

    /// Only new replacement units carry capture provenance.
    pub fn record_capture(&mut self, id: UnitId, previous: PlayerId) {
        if let Some(u) = self.state.units.get(id) {
            self.state.placements.captured_from.push((id, previous));
            self.deltas.push(Delta::UnitChanged { id, owner: u.owner });
        }
    }

    pub fn move_unit(&mut self, id: UnitId, to: PlotId) {
        self.break_escort(id);
        self.move_one(id, to);
    }

    /// Place just this member, preserving the formation even if the
    /// other members stay at the old location.
    pub fn move_one(&mut self, id: UnitId, to: PlotId) {
        self.place_member(id, to, false);
    }

    // An explicit Placement::Set removes and appends even a member
    // already at the destination of a partially displaced formation.
    pub(super) fn place_member(&mut self, id: UnitId, to: PlotId, explicit: bool) {
        let (owner, from, tribe) = {
            let u = self.state.units.get_mut(id).expect("live unit");
            let from = u.plot;
            u.plot = to;
            (u.owner, from, u.tribe)
        };
        if self.state.units.get(id).unwrap().escort.is_some() {
            for member in self.state.escort_group(id).members() {
                self.set_formation_plot(member, to);
            }
        } else if !self.state.displaced.is_empty() {
            self.clear_displacement(id);
        }
        if explicit || from != to {
            if from != to && !self.state.waypoints.is_empty() {
                self.take_waypoints(id);
                // A friendly unit leaving the goal prompts a waiting civilian
                // to reconsider its approach during closing automation
                // (Standard 44, 221295 and 221344).
                self.state.waypoints.retain(|(unit, steps)| {
                    if steps.first().is_some_and(|step| step.plot == from)
                        && self
                            .state
                            .units
                            .get(*unit)
                            .is_some_and(|u| u.owner == owner && u.avoid_capture)
                    {
                        self.deltas.push(Delta::OrderChanged { unit: *unit });
                        return false;
                    }
                    true
                });
            }
            self.state.placements.arrive(id);
            // A scout can die in combat or change hands before sight is
            // published. Its exploration role belongs to this placement.
            let scout = tribe
                .and_then(|t| self.state.tribes.get(t.index()))
                .is_some_and(|t| t.scout == id);
            self.deltas.push(Delta::UnitMoved {
                tribe,
                scout,
                id,
                owner,
                from,
                to,
            });
        }
    }

    /// Mutate transient unit fields (HP, movement, attacks, orders) without changing plot/owner.
    #[inline]
    pub fn edit_unit(&mut self, id: UnitId, f: impl FnOnce(&mut Unit)) {
        if let Some(u) = self.state.units.get_mut(id) {
            let old_plot = u.plot;
            let old_owner = u.owner;
            let old_kind = u.kind;
            let old_order = u.standing_order;
            let old_promotions = u.promotions;
            let old_level = u.level;
            let old_xp = u.xp;
            f(u);
            if u.avoid_capture
                && !matches!(
                    u.standing_order,
                    crate::StandingOrder::MoveTo { .. }
                        | crate::StandingOrder::QueuedMoveTo { .. }
                        | crate::StandingOrder::HeldMoveTo { .. }
                )
            {
                u.avoid_capture = false;
            }
            let cleared_heal = u.hp >= Unit::MAX_HP
                && matches!(
                    u.standing_order,
                    crate::StandingOrder::FortifyUntilHealed | crate::StandingOrder::HeldHeal
                );
            if cleared_heal {
                u.standing_order = crate::StandingOrder::None;
            }
            if old_kind != u.kind || old_promotions != u.promotions {
                self.deltas.push(Delta::SightChanged { owner: old_owner });
            }
            debug_assert_eq!(u.plot, old_plot, "use WorldMut::move_unit to change plot");
            debug_assert_eq!(
                u.owner, old_owner,
                "use WorldMut::transfer_unit to change owner"
            );
            self.deltas.push(Delta::UnitChanged {
                id,
                owner: old_owner,
            });
            let new_order = u.standing_order;
            if old_level != u.level || old_xp > u.xp {
                self.forget_promotion_notice(id);
                self.edit_unit_grants(id, |g| g.promotion_checked = false);
            }
            // SetDamage clears the entire Heal queue and the shared path.
            // Linked units keep their destinations, but must replan.
            if cleared_heal && !self.state.waypoints.is_empty() {
                for other in self.state.escort_group(id).others(id) {
                    self.take_waypoints(other);
                }
            }
            if old_order != new_order && !self.state.teleports.is_empty() {
                use crate::StandingOrder::*;
                if !matches!(
                    (old_order, new_order),
                    (_, Teleport | HeldTeleport)
                        | (HeldExplore, AutomateExploration)
                        | (HeldMoveTo { .. }, QueuedMoveTo { .. })
                        | (HeldMoveTo { .. } | QueuedMoveTo { .. }, MoveTo { .. })
                        | (HeldHeal, FortifyUntilHealed)
                        | (Alert, AlertSentry)
                ) {
                    self.discard_teleports(id);
                }
            }
            if old_order != new_order
                && !self.state.waypoints.is_empty()
                && !matches!((old_order,new_order),
                    (crate::StandingOrder::HeldMoveTo{destination:a,..} | crate::StandingOrder::QueuedMoveTo{destination:a,..},
                     crate::StandingOrder::MoveTo{destination:b,..} | crate::StandingOrder::QueuedMoveTo{destination:b,..}) if a==b)
            {
                self.take_waypoints(id);
            }
        }
    }

    pub fn transfer_unit(&mut self, id: UnitId, new_owner: PlayerId) {
        self.break_escort(id);
        self.clear_displacement(id);
        let (old_owner, plot, tribe) = {
            let u = self.state.units.get_mut(id).expect("live unit");
            let old = u.owner;
            let tribe = if old != new_owner {
                u.tribe.take()
            } else {
                None
            };
            if old != new_owner {
                self.deltas.depart(u);
                if u.has_pending_operation() {
                    u.standing_order = crate::StandingOrder::None;
                }
                u.moved_into_zoc = false;
            }
            u.owner = new_owner;
            (old, u.plot, tribe)
        };
        if let Some(tribe) = tribe {
            self.leave_tribe(tribe, id);
        }
        if old_owner != new_owner {
            self.discard_teleports(id);
            self.detach_levy(id);
            self.forget_capture(id);
            self.clear_unit_grants(id);
            self.take_waypoints(id);
            self.destroy_base(Base::Carrier(id));
            if let Some(old_p) = self.state.players.get_mut(old_owner) {
                old_p.detach_unit(id, None);
                old_p.tourism.bands.retain(|b| b.unit != id);
            }
            if let Some(new_p) = self.state.players.get_mut(new_owner) {
                new_p.attach_unit(id);
                self.state.had_units.insert(new_owner.index());
            }
            self.deltas.push(Delta::UnitRemoved {
                id,
                owner: old_owner,
                tribe,
                plot,
            });
            self.state.placements.arrive(id);
            self.deltas.push(Delta::UnitSpawned {
                id,
                owner: new_owner,
                tribe: None,
                plot,
            });
        }
    }

    /// Immediate destruction, including the voluntary Delete command.
    pub fn remove_unit(&mut self, id: UnitId) -> Option<Unit> {
        let unit = self.remove_from_play(id, false)?;
        self.detach_levy(id);
        Some(unit)
    }

    pub fn delay_unit_death(&mut self, id: UnitId) -> Option<Unit> {
        let unit = self.remove_for_replacement(id)?;
        self.detach_levy(id);
        Some(unit)
    }

    pub fn finish_unit_turn(&mut self, pass: UnitTurnEnd) {
        let player = pass.owner;
        if let Some(p) = self.state.players.get_mut(player)
            && pass.finish(p)
        {
            self.deltas.push(Delta::PlayerChanged { player });
        }
    }

    /// Only a same-owner upgrade carries a levy contract to the new ID.
    pub fn remove_for_replacement(&mut self, id: UnitId) -> Option<Unit> {
        self.remove_from_play(id, true)
    }

    fn remove_from_play(&mut self, id: UnitId, delayed: bool) -> Option<Unit> {
        self.break_escort(id);
        self.clear_displacement(id);
        let unit = self.state.units.remove(id)?;
        if unit.plot.is_some() {
            self.deltas.depart(&unit);
        }
        let pending = delayed.then(|| {
            (
                &unit,
                self.state.unit_grants(id).ignore_resource_maintenance,
            )
        });
        self.clear_unit_grants(id);
        self.release_archaeologist(id);
        self.forget_capture(id);
        self.state
            .placements
            .captured_from
            .retain(|(u, _)| *u != id);
        // Plunder, disbanding and destruction all end the Trader's route.
        let route = self
            .state
            .trade_routes
            .iter()
            .find_map(|(rid, r)| (r.trader_unit == id).then_some(rid));
        if let Some(rid) = route {
            self.remove_trade_route(rid);
        }
        if let Some(tribe) = unit.tribe {
            self.leave_tribe(tribe, id);
        }
        self.take_waypoints(id);
        self.discard_teleports(id);
        if !self.state.flights.is_empty() {
            self.state.flights.retain(|f| f.unit != id);
            self.destroy_base(Base::Carrier(id));
        }
        if let Some(p) = self.state.players.get_mut(unit.owner) {
            if p.center_arrival == id {
                p.center_arrival = UnitId::NONE;
            }
            p.detach_unit(id, pending);
            p.tourism.bands.retain(|b| b.unit != id);
        }
        if unit.plot.is_some() {
            self.deltas.push(Delta::UnitRemoved {
                id,
                owner: unit.owner,
                tribe: unit.tribe,
                plot: unit.plot,
            });
        } else {
            self.deltas
                .push(Delta::PlayerChanged { player: unit.owner });
        }
        Some(unit)
    }
}
