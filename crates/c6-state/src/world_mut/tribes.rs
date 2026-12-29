use super::*;
use crate::Tribe;
use c6_core::TribeId;
use c6_rules::barbarians::TribeName;

impl WorldMut<'_> {
    pub fn record_barbarian_capture(&mut self, civilian: UnitId, captor: UnitId) {
        let Some(u) = self.state.units.get(civilian) else {
            return;
        };
        let owner = u.owner;
        if self
            .state
            .units
            .get(captor)
            .is_none_or(|g| g.owner != owner)
        {
            return;
        }
        let origin = u.plot;
        // The capture trigger assigns both actors, even if the captor
        // already had a controller. Tribe affiliation and the army roster
        // are distinct. Losing the last member closes the old operation.
        if let Some(tribe) = self.state.units.get(captor).and_then(|g| g.tribe) {
            self.leave_tribe(tribe, captor);
        }
        self.forget_capture(captor);
        self.state.placements.barbarian_sequence += 1;
        self.state
            .placements
            .barbarian_captures
            .push(crate::game::BarbarianCapture {
                sequence: self.state.placements.barbarian_sequence,
                civilian,
                captor,
                origin,
            });
        self.deltas.push(Delta::UnitChanged {
            id: civilian,
            owner,
        });
    }

    pub fn release_barbarian_capture(&mut self, civilian: UnitId) {
        if let Some(u) = self.state.units.get(civilian) {
            let owner = u.owner;
            self.forget_capture(civilian);
            self.deltas.push(Delta::UnitChanged {
                id: civilian,
                owner,
            });
        }
    }

    pub(super) fn forget_capture(&mut self, id: UnitId) {
        self.state
            .placements
            .barbarian_captures
            .retain(|c| c.civilian != id && c.captor != id);
    }

    pub fn place_camp(&mut self, plot: PlotId, turn: u32) {
        if !self.state.board.camps.contains(plot.index()) {
            self.set_improvement(plot, c6_core::ImprovementKind::NONE);
            let site = SightImprovement::read(&self.state.board, plot);
            // Outposts are built by the barbarian player. Their improvement
            // ownership supplies first-ring sight even without a garrison.
            if let Some((owner, _)) = self
                .state
                .players
                .iter()
                .find(|(_, p)| p.kind == crate::PlayerKind::Barbarian)
            {
                let b = &mut self.state.board;
                let before = b.sight_owners(plot);
                b.assign_improvement(plot, owner);
                self.deltas.plot_sight(plot, before, b.sight_owners(plot));
            }
            self.state.board.camps.insert(plot.index());
            self.deltas
                .improvement_change(&self.state.board, plot, site);
            self.state.camps.push(BarbarianCamp {
                plot,
                spawned_turn: turn,
                tribe: None,
            });
            self.deltas.push(Delta::PlotChanged { plot });
        }
    }

    pub fn place_meteor(&mut self, plot: PlotId) {
        self.place_village(plot);
        self.state.board.meteor_sites.push(plot);
    }

    pub fn place_village(&mut self, plot: PlotId) {
        self.state.board.meteor_sites.retain(|&p| p != plot);
        // A meteor can replace a player-built improvement beyond the
        // border. Its owner's sight contribution must disappear as well.
        if self.state.board.improvement(plot).is_some() {
            self.set_improvement(plot, c6_core::ImprovementKind::NONE);
        }
        let site = SightImprovement::read(&self.state.board, plot);
        self.state.board.villages.insert(plot.index());
        self.deltas
            .improvement_change(&self.state.board, plot, site);
        self.deltas.push(Delta::PlotChanged { plot });
    }

    // An annexed camp or village can already have an improvement owner.
    // Releasing that site leaves the territory's own sight intact.
    fn clear_tribal_site(&mut self, plot: PlotId) {
        let b = &mut self.state.board;
        let before = b.sight_owners(plot);
        b.clear_improvement(plot);
        self.deltas.plot_sight(plot, before, b.sight_owners(plot));
    }

    pub fn take_goody(&mut self, plot: PlotId) -> bool {
        let site = SightImprovement::read(&self.state.board, plot);
        if self.state.board.villages.remove(plot.index()) {
            self.state.board.meteor_sites.retain(|&p| p != plot);
            self.clear_tribal_site(plot);
            self.deltas
                .improvement_change(&self.state.board, plot, site);
            self.deltas.plot_changed_preserving_paths(plot);
            true
        } else {
            false
        }
    }

    pub fn report_camp_cleared(&mut self, player: PlayerId, plot: PlotId) {
        self.deltas.push(Delta::CampCleared { player, plot });
    }

    pub fn report_meteor_claimed(&mut self, player: PlayerId, plot: PlotId) {
        self.deltas.push(Delta::MeteorClaimed { player, plot });
    }

    pub fn report_village_reward(&mut self, reward: crate::delta::VillageReward) {
        self.deltas.push(Delta::VillageReward(reward));
    }

    pub fn report_village_claimed(&mut self, player: PlayerId, plot: PlotId) {
        self.deltas.push(Delta::VillageClaimed { player, plot });
    }

    pub fn remove_camp(&mut self, rules: &c6_rules::CompiledRules, plot: PlotId) -> bool {
        let site = SightImprovement::read(&self.state.board, plot);
        if !self.state.board.camps.remove(plot.index()) {
            return false;
        }
        self.clear_tribal_site(plot);
        self.deltas
            .improvement_change(&self.state.board, plot, site);
        // XP2 OnImprovementDestroyed checks the primary layer even for annexation.
        let occupant = self
            .state
            .units()
            .iter()
            .filter_map(|(id, u)| {
                let def = rules.unit(u.kind);
                (u.plot == plot
                    && def.on_primary_layer()
                    && self.state.players().get(u.owner)?.kind != crate::PlayerKind::Barbarian)
                    .then_some((id, u.owner))
            })
            .min_by_key(|(id, _)| self.state.arrival_order(*id))
            .map(|(_, owner)| owner);
        // A camp may have been founded again on a previous tribe's site.
        for (i, t) in self.state.tribes.iter_mut().enumerate() {
            if t.camp != plot {
                continue;
            }
            t.alive = false;
            t.rampage_target = occupant.or(t.rampage_target);
            // OnImprovementDestroyed retires the outpost, without
            // resetting its trees. Existing controllers keep the original
            // rally plot and roster. The lost camp can no longer spawn.
            t.needed = [0; 4];
            t.defender = UnitId::NONE;
            self.deltas.push(Delta::TribeChanged {
                tribe: TribeId::from_index(i),
            });
        }
        self.state.camps.retain(|c| c.plot != plot);
        self.deltas.push(Delta::PlotChanged { plot });
        true
    }

    pub fn set_clan_claim_counter(&mut self, count: u32) {
        self.state.clan_claim_counter = Some(count);
        self.deltas.push(Delta::CampsChanged);
    }

    /// Reserved player slots, in configuration order. Empty in standard games.
    pub fn set_clan_seats(&mut self, seats: Vec<(c6_rules::CityState, c6_rules::Difficulty)>) {
        self.state.clan_seats = seats;
        self.deltas.push(Delta::CampsChanged);
    }

    pub fn start_tribe(&mut self, camp: PlotId, name: TribeName) -> Option<TribeId> {
        let site = self
            .state
            .camps
            .iter_mut()
            .find(|c| c.plot == camp && c.tribe.is_none())?;
        let tribe = TribeId::from_index(self.state.tribes.len());
        self.state.tribes.push(Tribe {
            clan: self.state.clan_claim_counter.map(|_| crate::Clan {
                steal_cooldown: -1,
                ..Default::default()
            }),
            name,
            camp,
            alive: true,
            clan_raids: Vec::new(),
            transactions: Vec::new(),
            bribes: Vec::new(),
            incite_targets: Vec::new(),
            theft_order: Vec::new(),
            rampage_target: None,
            defender: UnitId::NONE,
            scout: UnitId::NONE,
            boldness: 0,
            military_count: 0,
            military_turns: 0,
            scout_turns: 0,
            report: None,
            report_sequence: 0,
            expedition_sequence: 0,
            delivered: Vec::new(),
            queue_checked: None,
            last_delivery: None,
            muster: None,
            needed: [0; 4],
            last_recruit: None,
            raid_score: 0,
            raided: Vec::new(),
            expedition: None,
        });
        site.tribe = Some(tribe);
        self.deltas.push(Delta::TribeFounded { tribe });
        self.deltas.push(Delta::CampsChanged);
        self.deltas.push(Delta::TribeChanged { tribe });
        Some(tribe)
    }

    pub(super) fn cancel_tribe_targets(&mut self, city: CityId) {
        let during_activation = self
            .state
            .players()
            .get(self.state.active_player())
            .is_some_and(|p| p.kind == crate::PlayerKind::Barbarian);
        for (i, t) in self.state.tribes.iter_mut().enumerate() {
            let mut changed = false;
            if t.report.is_some_and(|r| r.city == city) {
                t.report = None;
                if during_activation || !t.alive {
                    t.last_delivery = Some(self.state.turn);
                }
                changed = true;
            }
            if t.muster.is_some_and(|m| m.target.city == city) {
                t.muster = None;
                if during_activation || !t.alive {
                    t.last_recruit = Some(self.state.turn);
                }
                changed = true;
            }
            if t.expedition.as_ref().is_some_and(|e| e.target.city == city) {
                t.expedition = None;
                if during_activation || !t.alive {
                    t.last_recruit = Some(self.state.turn);
                }
                changed = true;
            }
            // A selected tree consumes its queue entry on activation,
            // even if the city is lost before its first recruitment order.
            if during_activation
                && t.raid_target(self.state.turn)
                    .is_some_and(|r| r.city == city)
            {
                if t.assembling_assault(self.state.turn) {
                    t.raided.pop();
                } else {
                    t.delivered.pop();
                }
                t.last_recruit = Some(self.state.turn);
                changed = true;
            }
            // Component IDs include the owner. Invalidate each occurrence
            // permanently, even if the same player later retakes this city.
            // Keep its place until the camp actually examines that slot.
            for queued in t.raided.iter_mut().chain(&mut t.delivered) {
                if queued.city == city {
                    queued.city = CityId::NONE;
                    changed = true;
                }
            }
            if changed {
                self.deltas.push(Delta::TribeChanged {
                    tribe: TribeId::from_index(i),
                });
            }
        }
    }

    pub(super) fn leave_tribe(&mut self, id: TribeId, unit: UnitId) {
        let during_activation = self
            .state
            .players()
            .get(self.state.active_player())
            .is_some_and(|p| p.kind == crate::PlayerKind::Barbarian);
        let Some(t) = self.state.tribes.get_mut(id.index()) else {
            return;
        };
        let mut changed = false;
        if t.scout == unit && t.report.take().is_some() {
            changed = true;
        }
        if let Some(e) = t.expedition.as_mut() {
            let count = e.members.len();
            e.members.retain(|&u| u != unit);
            changed |= count != e.members.len();
            if e.members.is_empty() {
                t.expedition = None;
                if during_activation || !t.alive {
                    t.last_recruit = Some(self.state.turn);
                }
            }
        }
        if changed {
            self.deltas.push(Delta::TribeChanged { tribe: id });
        }
    }

    pub fn set_raid_cooldown(&mut self, target: PlayerId, turn: u32) {
        if self.state.players.get(target).is_none() {
            return;
        }
        self.state
            .raid_cooldowns
            .resize(self.state.players.slot_count(), 0);
        self.state.raid_cooldowns[target.index()] = turn;
        self.deltas.push(Delta::RaidCooldownChanged { target });
    }

    pub fn edit_tribe(&mut self, tribe: TribeId, edit: impl FnOnce(&mut Tribe)) {
        if let Some(t) = self.state.tribes.get_mut(tribe.index()) {
            let report = t.report;
            let idle = t.muster.is_none() && t.expedition.is_none();
            edit(t);
            if t.report.is_some() && report != t.report {
                self.state.placements.barbarian_sequence += 1;
                t.report_sequence = self.state.placements.barbarian_sequence;
            }
            // A successful muster keeps its original operation slot.
            if idle && (t.muster.is_some() || t.expedition.is_some()) {
                self.state.placements.barbarian_sequence += 1;
                t.expedition_sequence = self.state.placements.barbarian_sequence;
            }
            self.deltas.push(Delta::TribeChanged { tribe });
        }
    }
}
