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
        let plot = unit.plot;
        let id = self.insert_unit(unit);
        self.place_recruit(id, plot, scout);
        id
    }

    pub(crate) fn place_recruit(&mut self, id: UnitId, plot: PlotId, scout: bool) {
        let def = self.state.rules().unit(self.unit(id).kind);
        self.state.placements.register(def.layer_mask());
        if plot.is_some() {
            self.state.units.get_mut(id).unwrap().plot = plot;
            self.state.placements.arrive(id);
            // Placement dispatches sight with the default AI. CreateScouts
            // assigns Explore to combat ships only after this callback.
            use c6_core::UnitKind::*;
            let u = self.unit(id);
            let explore = matches!(
                u.kind,
                Scout
                    | Ranger
                    | Skirmisher
                    | SpecOps
                    | CreeOkihtcitaw
                    | IncaWarakaq
                    | ScottishHighlander
                    | Naturalist
            );
            if let Some(tribe) = u.tribe
                && (explore || scout)
            {
                self.state.tribes[tribe.index()].explorers.push(id);
            }
            self.unit_placed(id, None, plot, explore);
        }
        // GDR_VETERAN_NAME sets the level once. It neither grants XP nor
        // emits a promotion-earned signal.
        if def.flags.ability_tags.matches(c6_rules::AbilityTags::ROBOT) {
            self.set_unit_level(id, self.unit(id).level.saturating_add(2));
        }
    }

    /// Failed placement still consumes an ID and a roster slot, without
    /// entering a map layer or revealing any tiles.
    pub fn spawn_unplaced(&mut self, mut unit: Unit) -> UnitId {
        unit.plot = PlotId::NONE;
        self.insert_unit(unit)
    }

    fn insert_unit(&mut self, mut unit: Unit) -> UnitId {
        let id = UnitId::from_index(self.state.units.slot_count());
        unit.id = id;
        let owner = unit.owner;
        let inserted = self.state.units.insert(unit);
        debug_assert_eq!(id, inserted);
        if let Some(p) = self.state.players.get_mut(owner) {
            p.attach_unit(id);
            self.state.had_units.insert(owner.index());
        }
        self.religious_shores(&unit, true);
        self.state.unit_tables(id);
        id
    }

    /// Only new replacement units carry capture provenance.
    pub fn record_capture(&mut self, id: UnitId, previous: PlayerId) {
        if self.state.units.get(id).is_some() {
            self.state.placements.captured_from.push((id, previous));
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

    // PlotAdjacentFriendlyUnitTagMatches listens for movement to a valid
    // location. Losing a Guru leaves the requirement met for stationary
    // neighbors while another grant of the ability survives.
    fn guru_departure(&mut self, id: UnitId, removed: bool) {
        let source = self.unit(id);
        if source.plot.is_none() || self.rules().unit(source.kind).religious_heal == 0 {
            return;
        }
        let owner = source.owner;
        let plots = self.board().geometry().neighbors_raw(source.plot);
        for plot in plots.into_iter().filter(|p| p.is_some()) {
            let recipients: Vec<_> = self
                .state
                .units_at(plot)
                .filter(|&other| {
                    let u = self.unit(other);
                    self.rules().unit(u.kind).religious_strength > 0
                        && self
                            .state
                            .derived()
                            .guidance
                            .get(u.owner.index())
                            .is_some_and(|&n| n > 0)
                        && crate::progression::religion::guru::friendly(
                            self.state(),
                            u.owner,
                            owner,
                        )
                })
                .collect();
            for other in recipients {
                self.grants(other).unwrap().retained_guidance = removed;
            }
        }
    }

    // An explicit Placement::Set removes and appends even a member
    // already at the destination of a partially displaced formation.
    pub(super) fn place_member(&mut self, id: UnitId, to: PlotId, explicit: bool) {
        if explicit || self.unit(id).plot != to {
            self.guru_departure(id, to.is_none());
            if let Some(g) = self.state.unit_grants.get_mut(id.index()) {
                g.retained_guidance = false;
            }
        }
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
                            .is_some_and(|u| u.owner == owner && u.avoids_capture())
                    {
                        return false;
                    }
                    true
                });
            }
            self.state
                .congress
                .movement_sites
                .retain(|&(u, _, _)| u != id);
            self.state.placements.arrive(id);
            // Resolve the scout role while its tribe still owns this unit.
            let scout = tribe
                .and_then(|t| self.state.tribes.get(t.index()))
                .is_some_and(|t| t.explorers.contains(&id));
            self.unit_placed(id, Some(from), to, scout);
        }
    }

    /// Mutate transient unit fields (HP, movement, attacks, orders) without changing plot/owner.
    #[inline]

    pub fn transfer_unit(&mut self, id: UnitId, new_owner: PlayerId) {
        self.break_escort(id);
        self.clear_displacement(id);
        let prior = *self.state.units.get(id).expect("live unit");
        let (old_owner, plot, tribe) = {
            let u = self.state.units.get_mut(id).expect("live unit");
            let old = u.owner;
            let tribe = if old != new_owner {
                u.tribe.take()
            } else {
                None
            };
            if old != new_owner {
                if u.has_pending_operation() {
                    u.orders = crate::state::UnitOrders::IDLE;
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
            self.state
                .placements
                .religious_sites
                .retain(|&(u, _)| u != id);
            self.state
                .congress
                .movement_sites
                .retain(|&(u, _, _)| u != id);
            self.religious_shores(&prior, false);
            self.clear_unit_grants(id, old_owner);
            let returning = self
                .state
                .great_people
                .past
                .iter()
                .find(|p| p.recipient == Some((new_owner, id)))
                .copied();
            {
                let active = self.state.active_commanders();
                active.remove(old_owner, id);
                if let Some(past) = returning {
                    active.add(past);
                }
            }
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
            // Transfer keeps the slot alive. Remove it from the old stack
            // before sight callbacks can query the intermediate position.
            self.state.unlink_unit(id, plot);
            let transferred = *self.unit(id);
            self.religious_shores(&transferred, true);
            self.state.unit_tables(id);
            self.unit_removed(prior);
            self.state.placements.arrive(id);
            self.unit_placed(id, None, plot, false);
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
        {}
    }

    /// Only a same-owner upgrade carries a levy contract to the new ID.
    pub fn remove_for_replacement(&mut self, id: UnitId) -> Option<Unit> {
        self.remove_from_play(id, true)
    }

    fn remove_from_play(&mut self, id: UnitId, delayed: bool) -> Option<Unit> {
        self.break_escort(id);
        self.clear_displacement(id);
        let u = self.state.units.get(id)?;
        // Removal doesn't send OnUnitMoved. Retainers keeps the last
        // center arrival or district garrison until another attacker moves.
        if u.plot.is_some()
            && let Some(d) = self
                .state
                .board()
                .district(u.plot)
                .and_then(|d| self.state.districts().get(d))
            && let Some(city) = self.state.cities().get(d.city)
            && city.owner == u.owner
            && let Some(p) = self.state.players.get(u.owner)
            && p.has_policy_effects(c6_core::PolicyKind::Retainers)
            && (p.center_arrival == id
                || crate::economy::garrisons(self.state(), city).any(|v| v.id == id))
        {
            self.retain_garrison(u.owner, city.id);
        }
        let u = *self.unit(id);
        if delayed
            && u.plot.is_some()
            && self.runtime.is_live()
            && self.rules().unit(u.kind).flags.detects_concealed
        {
            crate::visibility::units::replace_sight(self, u, true);
        }
        self.guru_departure(id, true);
        let unit = self.state.units.remove(id)?;
        self.state.unlink_unit(id, unit.plot);

        self.religious_shores(&unit, false);
        self.clear_unit_grants(id, unit.owner);
        self.state.active_commanders().remove(unit.owner, id);
        self.release_archaeologist(id);
        self.forget_capture(id);
        self.state
            .placements
            .religious_sites
            .retain(|&(u, _)| u != id);
        self.state
            .congress
            .movement_sites
            .retain(|&(u, _, _)| u != id);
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
            p.detach_unit(id, delayed.then_some(&unit));
            p.tourism.bands.retain(|b| b.unit != id);
        }
        if unit.plot.is_some() {
            self.unit_removed(unit);
        }
        self.state.unit_tables(id);
        Some(unit)
    }
}
