//! Resolve feature grants before movement proceeds to the next stop.
use super::Simulator;
use c6_core::{EntityId, PlotId, UnitId};

impl Simulator {
    fn on_arrival(&mut self, id: UnitId, plot: PlotId) {
        let Some(unit) = self.state.units().get(id) else {
            return;
        };
        let def = self.rules.unit(unit.kind);
        let b = self.state.board();
        let grants = self.state.unit_grants(id);
        let current = grants.training;
        let mut pilgrim = false;
        let mut next = current;
        let site = b.landmark(plot);
        if let Some(grant) = site.and_then(|s| s.entry_training)
            && grant.accepts(def)
        {
            next.insert(grant);
        }
        let teleport = site.is_some_and(|s| s.teleport);
        for n in b
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            pilgrim |= grants.deferred_charges > 0 && b.natural_wonder(n).is_some();
            if let Some(grant) = b.landmark(n).and_then(|s| s.adjacent_training)
                && grant.accepts(def)
            {
                next.insert(grant);
            }
        }
        if pilgrim {
            let mut w = self.state.world_mut(&mut self.deltas);
            w.edit_unit_grants(id, |g| g.deferred_charges = 0);
            w.edit_unit(id, |u| {
                u.charges = u.charges.saturating_add(grants.deferred_charges)
            });
        }
        if next != current {
            use c6_rules::training::Training::Lysefjord;
            let mut w = self.state.world_mut(&mut self.deltas);
            w.edit_unit_grants(id, |g| g.training = next);
            if next.has(Lysefjord) && !current.has(Lysefjord) {
                crate::progression::experience::promote(&self.rules, &mut w, id);
            }
        }
        if teleport {
            let mut w = self.state.world_mut(&mut self.deltas);
            crate::movement::placement::queue_teleport(&self.rules, &mut w, id, plot);
        }
    }
    /// Manager::Activate advances an issuer's queue until an operation
    /// needs another activation. TeleportTo places in Start, even in HOLD.
    pub(super) fn advance_teleports(&mut self, id: UnitId) {
        use crate::movement::{allowance, placement};
        use c6_state::StandingOrder;
        while let Some(u) = self.state.units().get(id).copied() {
            if !matches!(
                u.standing_order,
                StandingOrder::Teleport | StandingOrder::HeldTeleport
            ) || crate::economy::trade::is_active_trader(&self.state, id)
            {
                break;
            }
            let mut w = self.state.world_mut(&mut self.deltas);
            let Some((to, pushed)) = w.front_teleport(id) else {
                break;
            };
            if !placement::can_teleport(&self.rules, w.state(), &u, to) {
                // A failed request from this turn is retained after moving.
                if pushed == w.state().turn()
                    && u.movement < allowance(&self.rules, w.state(), &u, u.plot, u.embarked)
                {
                    break;
                }
                w.complete_operation(id);
                continue;
            }
            placement::relocate_prefix(&self.rules, &mut w, id, to, Some(usize::MAX));
            if !w.state().flights().is_empty() {
                crate::combat::air::carrier_moved(&self.rules, &mut w, id, to);
            }
            if u.movement.is_zero() {
                w.edit_unit(id, |u| u.standing_order = StandingOrder::HeldTeleport);
                break;
            }
            w.complete_operation(id);
        }
    }

    pub(super) fn initial_arrivals(&mut self) {
        for i in 0..self.state.units().slot_count() {
            let id = UnitId::from_index(i);
            if let Some(u) = self.state.units().get(id) {
                self.on_arrival(id, u.plot);
            }
        }
    }
    /// Complete the gameplay effects of each arrival before the next
    /// movement step. Transfers emit a fresh spawn, so ignore entries
    /// belonging to a previous owner or an already removed unit.
    pub(super) fn resolve_arrivals(&mut self) {
        use c6_state::Delta;
        while let Some(delta) = self.deltas.next_placement() {
            let (unit, from, plot) = match delta {
                Delta::UnitSpawned {
                    id, owner, plot, ..
                } => (Some((id, owner)), None, plot),
                Delta::UnitMoved {
                    id,
                    owner,
                    from,
                    to,
                    ..
                } => (Some((id, owner)), Some(from), to),
                Delta::SpyPlaced {
                    from, to: Some(to), ..
                } => (None, from, to),
                _ => unreachable!(),
            };
            // CityHasGarrisonUnit listens to OnUnitMoved before either
            // district refresh. A qualifying move anywhere clears the
            // previous center's priority, even away from districts.
            if let Some((id, owner)) = unit
                && let Some(u) = self.state.units().get(id).filter(|u| u.owner == owner)
                && (self.rules.unit(u.kind).is_combat()
                    || self.rules.unit(u.kind).flags.theological_attack)
            {
                let next = if self
                    .state
                    .city_at_plot(plot)
                    .is_some_and(|(_, c)| c.owner == owner)
                {
                    id
                } else {
                    UnitId::NONE
                };
                if self.state.players().get(owner).unwrap().center_arrival != next {
                    self.state
                        .world_mut(&mut self.deltas)
                        .player_mut(owner)
                        .unwrap()
                        .set_center_arrival(next);
                }
            }
            // Placement refreshes the receiving district's city first and
            // then the previous one, before any post-move rewards.
            for q in [Some(plot), from].into_iter().flatten() {
                if let Some(d) = self.state.board().district(q)
                    && let Some(city) = self.state.districts().get(d).map(|d| d.city)
                {
                    crate::diplomacy::loyalty::refresh_trend(
                        &self.rules,
                        &mut self.state.world_mut(&mut self.deltas),
                        city,
                    );
                }
            }
            if let Some((id, owner)) = unit
                && self.state.units().get(id).is_some_and(|u| u.owner == owner)
            {
                self.on_arrival(id, plot);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c6_core::{NaturalWonderKind, PlayerId};
    use c6_rules::{Terrain, natural::SITES, stock_rules, training::Training};
    use c6_state::{Board, DeltaLog, GameState, Player, PlayerKind};

    const A: PlayerId = PlayerId::new(0);
    const B: PlayerId = PlayerId::new(1);
    const START: PlotId = PlotId::new(22);
    const ENTRY: PlotId = PlotId::new(23);
    const EXIT: PlotId = PlotId::new(87);

    fn fixture() -> Simulator {
        let (rules, ids) = stock_rules();
        let mut state = GameState::new(
            7,
            7,
            100,
            Board::new(12, 8, false, Terrain::Grassland),
            rules.wonders.len(),
        );
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        for actor in [A, B] {
            let mut p = Player::new(
                actor,
                format!("{actor:?}"),
                PlayerKind::Major,
                96,
                rules.techs.len(),
                rules.civics.len(),
                rules.units.len(),
                rules.resources.len(),
                ids.chiefdom,
            );
            p.techs.insert(rules.ocean_tech.unwrap().index());
            w.add_player(p);
        }
        // A single legal Bermuda exit, adjacent to Lysefjord.
        w.set_terrain(START, Terrain::Coast, false);
        w.set_terrain(ENTRY, Terrain::Ocean, false);
        w.set_terrain(EXIT, Terrain::Ocean, false);
        let bermuda = SITES.iter().position(|(_, site)| site.teleport).unwrap();
        let fjord = SITES
            .iter()
            .position(|(_, site)| site.adjacent_training == Some(Training::Lysefjord))
            .unwrap();
        w.set_natural_wonder(ENTRY, NaturalWonderKind::new(bermuda as u16));
        w.set_natural_wonder(PlotId::new(88), NaturalWonderKind::new(fjord as u16));
        Simulator::from_snapshot(state)
    }

    fn spawn(sim: &mut Simulator, p: PlotId) -> UnitId {
        crate::world::spawn_unit(
            &sim.rules,
            &mut sim.state.world_mut(&mut sim.deltas),
            A,
            sim.stock_ids.galley,
            p,
            None,
        )
    }

    #[test]
    fn sight_publication_cannot_trigger_or_consume_arrivals() {
        let mut sim = fixture();
        let id = spawn(&mut sim, START);
        sim.state.world_mut(&mut sim.deltas).move_unit(id, ENTRY);
        let calls = sim.state.rng().gameplay.call_count();
        sim.runtime
            .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
        sim.publish_sight();
        sim.publish_sight();
        assert!(sim.deltas.pending_sight().is_empty());
        assert_eq!(sim.state.units().get(id).unwrap().plot, ENTRY);
        assert_eq!(sim.state.rng().gameplay.call_count(), calls);
        assert!(
            !sim.state
                .unit_grants(id)
                .training
                .has(Training::MysteriousCurrents)
        );

        sim.resolve_arrivals();
        let ship = sim.state.units().get(id).unwrap();
        assert_eq!(
            (ship.plot, ship.standing_order),
            (ENTRY, c6_state::StandingOrder::Teleport)
        );
        assert_eq!(sim.state.rng().gameplay.call_count(), calls + 1);
        sim.advance_teleports(id);
        sim.resolve_arrivals();
        let ship = sim.state.units().get(id).unwrap();
        assert_eq!(ship.plot, EXIT);
        assert_eq!(ship.xp, ship.xp_for_next_level());
        let training = sim.state.unit_grants(id).training;
        assert!(training.has(Training::MysteriousCurrents));
        assert!(training.has(Training::Lysefjord));
        assert_eq!(sim.state.rng().gameplay.call_count(), calls + 1);
        let n = sim.deltas.entries().len();
        sim.resolve_arrivals();
        assert_eq!(sim.deltas.entries().len(), n);
        assert!(!sim.deltas.pending_sight().is_empty());
        sim.runtime
            .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
        sim.publish_sight();
        sim.runtime.verify_matches_rebuild(&sim.state).unwrap();
        assert_eq!(sim.state.rng().gameplay.call_count(), calls + 1);
    }

    #[test]
    fn transfers_ignore_previous_owner_waypoints_and_reapply_spawn_effects() {
        let mut sim = fixture();
        let id = spawn(&mut sim, EXIT);
        let removed = spawn(&mut sim, ENTRY);
        let calls = sim.state.rng().gameplay.call_count();
        {
            let mut w = sim.state.world_mut(&mut sim.deltas);
            w.remove_unit(removed);
            w.move_unit(id, START);
            w.transfer_unit(id, B);
        }
        sim.resolve_arrivals();
        assert_eq!(sim.state.units().get(id).unwrap().xp, 0);
        assert_eq!(sim.state.rng().gameplay.call_count(), calls);
        sim.deltas.clear();
        sim.state.world_mut(&mut sim.deltas).move_unit(id, EXIT);
        sim.resolve_arrivals();
        assert!(sim.state.units().get(id).unwrap().can_promote());
        {
            let mut w = sim.state.world_mut(&mut sim.deltas);
            w.edit_unit(id, |u| u.xp = 0);
            w.transfer_unit(id, A);
        }
        sim.resolve_arrivals();
        assert!(sim.state.units().get(id).unwrap().can_promote());
        assert!(sim.state.unit_grants(id).training.has(Training::Lysefjord));
    }

    #[test]
    fn queued_exits_revalidate_in_order_without_redrawing_and_expire_on_replacement() {
        let mut sim = fixture();
        let id = spawn(&mut sim, ENTRY);
        sim.resolve_arrivals();
        let calls = sim.state.rng().gameplay.call_count();
        let other = PlotId::new(41);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        w.set_terrain(other, Terrain::Ocean, false);
        w.append_teleport(id, other);
        w.set_terrain(EXIT, Terrain::Coast, false);
        w.set_turn(5);
        let mut killed = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut gone = killed.world_mut(&mut log);
        gone.remove_for_replacement(id);
        assert!(gone.front_teleport(id).is_none());
        sim.advance_teleports(id);
        let u = sim.state.units().get(id).unwrap();
        assert_eq!(u.plot, other);
        assert!(!u.has_pending_operation());
        assert_eq!(sim.state.rng().gameplay.call_count(), calls);
    }

    #[test]
    fn consumed_bermuda_spawn_never_retries_when_a_new_exit_appears() {
        let mut sim = fixture();
        sim.state
            .world_mut(&mut sim.deltas)
            .set_terrain(EXIT, Terrain::Coast, false);
        let id = spawn(&mut sim, ENTRY);
        sim.resolve_arrivals();
        let calls = sim.state.rng().gameplay.call_count();
        sim.state
            .world_mut(&mut sim.deltas)
            .set_terrain(EXIT, Terrain::Ocean, false);
        // No sight publication took place between the two checks.
        sim.resolve_arrivals();
        assert_eq!(sim.state.units().get(id).unwrap().plot, ENTRY);
        assert_eq!(sim.state.rng().gameplay.call_count(), calls);
        assert!(
            sim.state
                .unit_grants(id)
                .training
                .has(Training::MysteriousCurrents)
        );
    }
    #[test]
    fn bermuda_waits_for_the_remaining_route_across_checkpoint_and_cancellation() {
        use crate::{Command, MovementOrder};
        let (r, ids) = stock_rules();
        let mut sim = fixture().with_runtime_verification(true);
        let g = sim.state.board().geometry();
        let start = PlotId::new(11);
        let distant = g
            .neighborhood(ENTRY, 2)
            .find(|&p| g.distance(p, start) == 3)
            .unwrap();
        let destination = START;
        let mut w = sim.state.world_mut(&mut sim.deltas);
        w.set_active_player(A);
        w.set_terrain(start, Terrain::Coast, false);
        crate::world::spawn_unit(r, &mut w, B, ids.warrior, distant, None);
        crate::world::spawn_unit(r, &mut w, B, ids.settler, PlotId::new(0), None);
        crate::world::spawn_unit(r, &mut w, A, ids.settler, PlotId::new(95), None);
        let ship = spawn(&mut sim, start);
        sim.state.world_mut(&mut sim.deltas).edit_unit(ship, |u| {
            u.movement = c6_core::MovementPoints::from_whole(1)
        });
        sim.runtime
            .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
        sim.publish_sight();
        assert!(!sim.state.diplomacy().has_met(A, B));
        let mut restored = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
        let command = Command::Movement(MovementOrder::MoveVia {
            unit: ship,
            via: vec![ENTRY],
            destination,
        });
        let report = sim.execute(A, command.clone()).unwrap();
        assert_eq!(report, restored.execute(A, command).unwrap());
        assert_eq!(sim.state, restored.state);
        assert!(sim.state.diplomacy().has_met(A, B));
        assert_eq!(sim.state.units().get(ship).unwrap().plot, ENTRY);
        assert!(matches!(
            sim.state.units().get(ship).unwrap().standing_order,
            c6_state::StandingOrder::MoveTo { .. }
        ));
        assert!(
            !sim.state
                .players()
                .get(A)
                .unwrap()
                .visible
                .contains(EXIT.index())
        );
        let mut cancelled =
            Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
        cancelled
            .execute(A, Command::Movement(MovementOrder::Cancel { unit: ship }))
            .unwrap();
        assert!(
            cancelled
                .state
                .world_mut(&mut cancelled.deltas)
                .front_teleport(ship)
                .is_none()
        );
        let mut restored = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
        for actor in [A, B] {
            let report = sim.execute(actor, Command::ForceEndTurn).unwrap();
            assert_eq!(
                report,
                restored.execute(actor, Command::ForceEndTurn).unwrap()
            );
            cancelled.execute(actor, Command::ForceEndTurn).unwrap();
            assert_eq!(sim.state, restored.state);
        }
        assert_eq!(cancelled.state.units().get(ship).unwrap().plot, ENTRY);
        let player = sim.state.players().get(A).unwrap();
        assert!(player.discovered.contains(distant.index()));
        assert!(!player.visible.contains(distant.index()));
        assert!(player.visible.contains(EXIT.index()));
        let u = sim.state.units().get(ship).unwrap();
        assert_eq!(u.plot, EXIT);
        assert_eq!(u.standing_order, c6_state::StandingOrder::None);
        assert!(
            sim.state
                .world_mut(&mut sim.deltas)
                .take_waypoints(ship)
                .is_empty()
        );
    }
}
