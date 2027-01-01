use super::*;
use crate::state::Tribe;
use c6_core::TribeId;
use c6_rules::barbarians::TribeName;

use crate::state::{Clan, ClanTransaction, Expedition, ExpeditionProgress, Muster, ScoutReport};
use c6_rules::barbarians::{ClanDeal, TribeKind};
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
        let g = self.state.units.get(captor).unwrap();
        // OnAiEvent assigns both units directly. It does not bid for the
        // captor through ReleaseUnits. The new tree initially targets the
        // capture plot, even if that is not a camp.
        if let Some(id) = g.tribe {
            // A capture transfers control during execution, after the raid
            // evaluated its roster. An empty team fails on its next update.
            self.lose_raider(id, captor);
        }
        let destination = self.board().has_camp(origin).then_some(origin);
        self.state.placements.barbarian_sequence += 1;
        self.forget_capture(captor);
        self.state
            .placements
            .barbarian_captures
            .push(crate::state::game::BarbarianCapture {
                sequence: self.state.placements.barbarian_sequence,
                civilian,
                captor,
                origin,
                destination,
            });
    }

    // Military::UpdateOps evaluates backups for existing operations.
    // A tree reached later in the capture pass has no backup yet.
    pub fn choose_captive_camps(&mut self) {
        for i in 0..self.state.placements.barbarian_captures.len() {
            let event = self.state.placements.barbarian_captures[i];
            if event.destination.is_some() {
                continue;
            }
            let origin = event.origin;
            let u = self.unit(event.civilian);
            let g = self.unit(event.captor);
            let owner = u.owner;
            let def = self.state.rules().unit(g.kind);
            // Make Formation accepts UNITTYPE_LAND_COMBAT, including
            // scouts. The march also requires UNITAI_COMBAT at Operation
            // Is Ready. A recon guard stays paired but cannot lead it.
            let destination = if def.domain != c6_rules::Domain::Land
                || !def.is_combat()
                || def.class == c6_rules::UnitClass::Recon
            {
                None
            } else if self.board().has_camp(origin) {
                Some(origin)
            } else {
                let strength = [u, g]
                    .into_iter()
                    .map(|unit| {
                        let d = self.state.rules().unit(unit.kind);
                        d.melee.max(d.ranged) - (crate::state::Unit::MAX_HP - unit.hp) / 10
                    })
                    .sum::<i16>();
                let advantage = strength - 6;
                let odds = ((f32::from(advantage) + 1.) * 0.5).min(0.9);
                let area = self.board().area(origin);
                // Owned camps grant sight when placed. The last equal bid
                // wins in that knowledge order, including same-turn camps.
                self.state
                    .camps
                    .iter()
                    .map(|c| c.plot)
                    .filter(|p| {
                        area.contains(p.index())
                            && self
                                .state
                                .players
                                .get(owner)
                                .unwrap()
                                .discovered
                                .contains(p.index())
                    })
                    .max_by_key(|&p| {
                        let delay = (self.board().geometry().distance(origin, p) * 3 / 4) as i32
                            + i32::from((-advantage).max(0));
                        (0.97f32.powf(delay as f32) * odds * 256.).floor() as i32
                    })
            };
            self.state.placements.barbarian_captures[i].destination = destination;
        }
    }

    pub fn release_barbarian_capture(&mut self, civilian: UnitId) {
        if self.state.units.get(civilian).is_some() {
            self.forget_capture(civilian);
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
            // Outposts are built by the barbarian player. Their improvement
            // ownership supplies first-ring sight even without a garrison.
            let barbarian = self
                .state
                .players
                .iter()
                .find(|(_, p)| p.kind == crate::state::PlayerKind::Barbarian)
                .map(|(id, _)| id);
            if let Some(owner) = barbarian {
                let b = &mut self.state.board;
                let before = b.sight_owners(plot);
                b.assign_improvement(plot, owner);
                let after = b.sight_owners(plot);
                self.plot_ownership_changed(plot, before, after);
            }
            self.state.board.camps.insert(plot.index());

            self.state.camps.push(BarbarianCamp {
                plot,
                spawned_turn: turn,
                tribe: None,
            });
            self.state.refresh_nearby_yields(plot);
            self.land_use_changed(plot, true);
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
        self.state.board.villages.insert(plot.index());

        self.state.refresh_nearby_yields(plot);
        self.land_use_changed(plot, true);
    }

    // An annexed camp or village can already have an improvement owner.
    // Releasing that site leaves the territory's own sight intact.
    fn clear_tribal_site(&mut self, plot: PlotId) {
        let b = &mut self.state.board;
        let before = b.sight_owners(plot);
        b.clear_improvement(plot);
        let after = b.sight_owners(plot);
        self.plot_ownership_changed(plot, before, after);
    }

    pub fn take_goody(&mut self, plot: PlotId) -> bool {
        if self.state.board.villages.remove(plot.index()) {
            self.state.board.meteor_sites.retain(|&p| p != plot);
            self.clear_tribal_site(plot);

            self.state.refresh_nearby_yields(plot);
            self.land_use_changed(plot, false);
            true
        } else {
            false
        }
    }

    pub fn remove_camp(&mut self, plot: PlotId) -> bool {
        let rules = self.state.rules();
        if !self.state.board.camps.remove(plot.index()) {
            return false;
        }
        self.clear_tribal_site(plot);

        // XP2 OnImprovementDestroyed checks the primary layer even for annexation.
        let occupant = self
            .state
            .units()
            .iter()
            .filter_map(|(id, u)| {
                let def = rules.unit(u.kind);
                (u.plot == plot
                    && def.on_primary_layer()
                    && self.state.players().get(u.owner)?.kind
                        != crate::state::PlayerKind::Barbarian)
                    .then_some((id, u.owner))
            })
            .min_by_key(|(id, _)| self.state.arrival_order(*id))
            .map(|(_, owner)| owner);
        // A camp may have been founded again on a previous tribe's site.
        for t in self.state.tribes.iter_mut() {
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
        }
        self.state.camps.retain(|c| c.plot != plot);
        self.state.refresh_nearby_yields(plot);
        self.land_use_changed(plot, true);
        true
    }

    pub fn set_clan_claim_counter(&mut self, count: u32) {
        self.state.clan_claim_counter = Some(count);
    }

    /// Reserved player slots, in configuration order. Empty in standard games.
    pub fn set_clan_seats(&mut self, seats: Vec<(c6_rules::CityState, c6_rules::Difficulty)>) {
        self.state.clan_seats = seats;
    }

    pub fn start_tribe(&mut self, camp: PlotId, name: TribeName) -> Option<TribeId> {
        let site = self
            .state
            .camps
            .iter_mut()
            .find(|c| c.plot == camp && c.tribe.is_none())?;
        let tribe = TribeId::from_index(self.state.tribes.len());
        self.state.tribes.push(Tribe {
            clan: self.state.clan_claim_counter.map(|_| crate::state::Clan {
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
            explorers: Vec::new(),
            scout_count: 0,
            boldness: 0,
            military_count: 0,
            military_turns: 0,
            scout_turns: 0,
            report: None,
            report_sequence: 0,
            spawn_interval: None,
            lost_army: false,
            returning: false,
            expedition_sequence: 0,
            delivered: Vec::new(),
            queue_checked: None,
            last_delivery: None,
            muster: None,
            needed: [0; 4],
            last_recruit: None,
            raid_score: 0,
            scored_this_turn: None,
            raided: Vec::new(),
            expedition: None,
        });
        site.tribe = Some(tribe);

        Some(tribe)
    }

    pub(super) fn cancel_tribe_targets(&mut self, city: CityId) {
        for t in self.state.tribes.iter_mut() {
            // Running trees retain the original objective until notification.
            if let Some(report) = t.report.as_mut().filter(|r| r.city == city) {
                report.city = CityId::NONE;
            }
            // Component IDs include the owner. Invalidate each occurrence
            // permanently, even if the same player later retakes this city.
            // Keep its place until the camp actually examines that slot.
            for queued in t.raided.iter_mut().chain(&mut t.delivered) {
                if queued.city == city {
                    queued.city = CityId::NONE;
                }
            }
        }
    }

    pub(super) fn leave_tribe(&mut self, id: TribeId, unit: UnitId) {
        let Some(t) = self.state.tribes.get_mut(id.index()) else {
            return;
        };
        t.explorers.retain(|&id| id != unit);
        if t.scout == unit {
            t.scout = UnitId::NONE;
        }
        self.lose_raider(id, unit);
    }

    fn lose_raider(&mut self, id: TribeId, unit: UnitId) {
        let speed = self.state.game_speed();
        let t = &mut self.state.tribes[id.index()];
        // Operation Pillage fails without units. Operation Move keeps
        // running with an empty team, both outbound and on the way home.
        let update = self.state.turn + u32::from(t.queue_checked == Some(self.state.turn));
        let returning = t.raid_return_due(update, speed) && !t.final_pillage(update, speed);
        if let Some(e) = t.expedition.as_mut()
            && e.members.contains(&unit)
        {
            e.members.retain(|&u| u != unit);
            e.recruits.retain(|&u| u != unit);
            if e.members.is_empty()
                && !returning
                && (e.assault || e.progress != ExpeditionProgress::Recruited)
            {
                t.expedition = None;
                t.last_recruit = Some(self.state.turn);
                // The tree fails on its next update. The camp still sees
                // its handle during the preceding OnTurnActivate, even
                // when the last unit died attacking (Windows 55, 41480).
                t.lost_army = true;
            }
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
    }
}

impl WorldMut<'_> {
    pub fn set_tribe_scout(&mut self, id: TribeId, scout: UnitId) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if scout.is_some() {
                if !t.explorers.contains(&scout) {
                    t.explorers.push(scout);
                }
                t.scout_count += 1;
            }
            if t.report.is_none() {
                t.scout = scout;
            }
        }
    }
    pub fn set_tribe_defender(&mut self, id: TribeId, defender: UnitId) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.defender = defender;
        }
    }

    pub fn set_tribe_kind(&mut self, id: TribeId, kind: TribeKind) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.name.kind = kind;
        }
    }
    pub fn set_tribe_boldness(&mut self, id: TribeId, boldness: i32) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.boldness = boldness;
        }
    }
    pub fn change_tribe_boldness(&mut self, id: TribeId, delta: i32) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.boldness = t.boldness.saturating_add(delta);
        }
    }
    pub fn set_tribe_raid_score(&mut self, id: TribeId, score: i32) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.raid_score = score;
            t.scored_this_turn = None;
        }
    }
    pub fn change_tribe_raid_score(&mut self, id: TribeId, delta: i32) {
        let turn = self.state.turn();
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            // Node 13 has already run when the team's pillage lands.
            if t.raid_score < 10 && t.raid_score.saturating_add(delta) >= 10 {
                t.scored_this_turn = Some(turn);
            }
            t.raid_score = t.raid_score.saturating_add(delta);
        }
    }
    pub(crate) fn start_scout_return(&mut self, id: TribeId) {
        let t = &mut self.state.tribes[id.index()];
        t.returning = true;
        let scout = t.scout;
        self.remove_tribe_expedition_member(id, scout, self.state.turn);
    }
    pub(crate) fn start_scout_report(
        &mut self,
        id: TribeId,
        unit: UnitId,
        report: Option<ScoutReport>,
    ) {
        self.state.tribes[id.index()].scout = unit;
        self.set_tribe_report(id, report);
    }
    pub fn set_tribe_report(&mut self, id: TribeId, report: Option<ScoutReport>) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if report.is_some() && report != t.report {
                self.state.placements.barbarian_sequence += 1;
                t.report_sequence = self.state.placements.barbarian_sequence;
                t.returning = false;
            }
            t.report = report;
        }
    }

    pub fn deliver_tribe_report(&mut self, id: TribeId, turn: u32) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.report = None;
            t.last_delivery = Some(turn);
        }
    }
    pub fn add_tribe_delivered_report(&mut self, id: TribeId, report: ScoutReport) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.delivered.push(report);
        }
    }
    pub fn clear_tribe_delivered_reports(&mut self, id: TribeId) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.delivered.clear();
        }
    }
    pub fn pop_tribe_delivered_report(&mut self, id: TribeId) -> Option<ScoutReport> {
        self.state.tribes.get_mut(id.index())?.delivered.pop()
    }
    pub fn add_tribe_raid_report(&mut self, id: TribeId, report: ScoutReport) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.raided.push(report);
        }
    }
    pub fn finish_tribe_raid(&mut self, id: TribeId, turn: u32, target: ScoutReport) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.expedition = None;
            t.last_recruit = Some(turn);
            t.raided.push(target);
        }
    }
    pub fn begin_tribe_muster(
        &mut self,
        id: TribeId,
        target: ScoutReport,
        started: u32,
        assault: bool,
    ) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            let idle = t.muster.is_none() && t.expedition.is_none();
            if !assault {
                t.raid_score = 0;
                t.scored_this_turn = None;
            }
            t.muster = Some(Muster {
                target,
                started,
                assault,
            });
            if idle {
                self.state.placements.barbarian_sequence += 1;
                t.expedition_sequence = self.state.placements.barbarian_sequence;
            }
        }
    }
    pub fn launch_tribe_expedition(
        &mut self,
        id: TribeId,
        target: ScoutReport,
        assault: bool,
        members: Vec<UnitId>,
        progress: ExpeditionProgress,
    ) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            let idle = t.muster.is_none() && t.expedition.is_none();
            t.expedition = Some(Expedition {
                recruited_turn: self.state.turn,
                recruits: if t.last_recruit == Some(self.state.turn) {
                    members.clone()
                } else {
                    Vec::new()
                },
                target,
                assault,
                members,
                progress,
            });
            if idle {
                self.state.placements.barbarian_sequence += 1;
                t.expedition_sequence = self.state.placements.barbarian_sequence;
            }
        }
    }
    pub fn cancel_tribe_expedition(&mut self, id: TribeId) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.expedition = None;
        }
    }
    pub fn add_tribe_expedition_member(&mut self, id: TribeId, unit: UnitId) {
        if let Some(t) = self
            .state
            .tribes
            .get_mut(id.index())
            .and_then(|t| t.expedition.as_mut())
        {
            if t.recruited_turn != self.state.turn {
                if t.progress != ExpeditionProgress::Assembled {
                    t.recruits.clear();
                }
                t.recruited_turn = self.state.turn;
            }
            t.recruits.push(unit);
            t.members.insert(0, unit);
        }
    }
    // Only the assault approach request has grouping enabled and can
    // carry unverified replacements to the next turn at the same goal.
    pub(crate) fn group_assault(&mut self, id: TribeId) {
        let e = self.state.tribes[id.index()].expedition.as_ref().unwrap();
        let pending = crate::world::barbarians::raids::outside_assault_group(self.state, e);
        self.state.tribes[id.index()]
            .expedition
            .as_mut()
            .unwrap()
            .recruits = pending;
    }
    pub fn set_tribe_expedition_progress(&mut self, id: TribeId, progress: ExpeditionProgress) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if let Some(e) = &mut t.expedition {
                if e.progress != progress && e.recruited_turn != self.state.turn {
                    e.recruits.clear();
                }
                e.progress = progress;
            }
        }
    }
    pub fn remove_tribe_expedition_member(&mut self, id: TribeId, unit: UnitId, turn: u32) {
        let speed = self.state.game_speed();
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            let returning = t.raid_return_due(turn, speed) && !t.final_pillage(turn, speed);
            if let Some(e) = &mut t.expedition
                && e.members.contains(&unit)
            {
                e.members.retain(|&u| u != unit);
                e.recruits.retain(|&u| u != unit);
                if e.members.is_empty()
                    && !returning
                    && (e.assault || e.progress != ExpeditionProgress::Recruited)
                {
                    t.expedition = None;
                    t.last_recruit = Some(turn);
                }
            }
        }
    }
    pub fn complete_tribe_muster(
        &mut self,
        id: TribeId,
        turn: u32,
        needed: [u8; 4],
        members: Vec<UnitId>,
        speed: c6_rules::GameSpeed,
    ) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            let Some(mut m) = t.muster.take() else { return };
            if t.last_recruit.is_none_or(|last| last < m.started) {
                m.started = turn;
            }
            t.last_recruit = Some(turn);
            t.spawn_interval = None;
            if needed == [0; 4] && !members.is_empty() {
                t.expedition = Some(Expedition {
                    recruited_turn: turn,
                    recruits: members.clone(),
                    target: m.target,
                    assault: m.assault,
                    members,
                    progress: ExpeditionProgress::Recruited,
                });
            } else {
                if t.alive {
                    t.needed = needed;
                }
                let limit = if m.assault { 15 } else { 10 };
                if turn.saturating_sub(m.started) < speed.adjust(limit) as u32 {
                    t.spawn_interval =
                        Some(t.name.kind.force(m.target.difficulty, !m.assault).interval);
                    t.muster = Some(m);
                } else {
                    // Both trees take the spawn-reset fallback into Operation Move.
                    t.expedition = Some(Expedition {
                        recruited_turn: turn,
                        recruits: vec![],
                        target: m.target,
                        assault: m.assault,
                        members: vec![],
                        progress: ExpeditionProgress::Recruited,
                    });
                }
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn reset_tribe_queue_check(&mut self, id: TribeId) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.queue_checked = None;
        }
    }
    pub fn take_queued_tribe_assault(
        &mut self,
        id: TribeId,
        turn: u32,
    ) -> Option<(ScoutReport, bool)> {
        let t = self.state.tribes.get_mut(id.index())?;
        t.queue_checked = Some(turn);
        if std::mem::take(&mut t.lost_army) {
            t.last_recruit = Some(turn);
            return None;
        }
        let assault = t.queued_assault()?;
        let idle = t.can_launch(turn);
        let queue = if assault {
            &mut t.raided
        } else {
            &mut t.delivered
        };
        let target = *queue.last()?;
        if target.city.is_none() {
            queue.pop();
            None
        } else if idle {
            queue.pop();
            Some((target, assault))
        } else {
            None
        }
    }
    pub fn record_tribe_member_lost(&mut self, id: TribeId, loser: UnitId, support: bool) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if t.explorers.contains(&loser) || t.scout == loser {
                t.scout_count -= 1;
                if t.scout == loser {
                    t.scout = UnitId::NONE;
                }
                t.scout_turns = 0;
                t.boldness -= 5;
            } else {
                if !support {
                    t.military_count -= 1;
                }
                if t.defender == loser {
                    t.defender = UnitId::NONE;
                }
                t.boldness -= 10;
            }
        }
    }
    pub fn set_tribe_recruitment_state(
        &mut self,
        id: TribeId,
        needed: [u8; 4],
        scout_turns: u8,
        military_count: i32,
        military_turns: u16,
        boldness_delta: i32,
    ) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if t.report.is_none() {
                t.report_sequence = 0;
            } else if t.scout.is_none() {
                // The dead courier's tree survives the activation lookup.
                t.report = None;
            }
            t.boldness += boldness_delta;
            t.needed = needed;
            t.scout_turns = scout_turns;
            t.military_count = military_count;
            t.military_turns = military_turns;
        }
    }
    pub fn set_tribe_military_turns(&mut self, id: TribeId, turns: u16) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.military_turns = turns;
        }
    }
    pub fn set_tribe_scout_turns(&mut self, id: TribeId, turns: u8) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.scout_turns = turns;
        }
    }

    pub fn set_tribe_last_recruit(&mut self, id: TribeId, turn: Option<u32>) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.last_recruit = turn;
        }
    }
    pub fn set_tribe_bribe(&mut self, id: TribeId, player: PlayerId, turns: u32) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if let Some(v) = t.bribes.iter_mut().find(|v| v.0 == player) {
                v.1 = turns;
            } else {
                t.bribes.push((player, turns));
            }
        }
    }
    pub fn age_tribe_bribes(&mut self, id: TribeId) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.bribes.retain_mut(|(_, turns)| {
                *turns = turns.saturating_sub(1);
                *turns > 0
            });
        }
    }
    pub fn add_tribe_incite_target(&mut self, id: TribeId, player: PlayerId) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.add_incite_target(player);
        }
    }
    pub fn record_clan_transaction(
        &mut self,
        id: TribeId,
        transaction: ClanTransaction,
        interval: u32,
    ) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.transactions.push(transaction);
            if let Some(clan) = t.clan.as_mut() {
                clan.change_conversion_points(transaction.deal.conversion());
            }
            match transaction.deal {
                ClanDeal::Bribe => {
                    if let Some(v) = t.bribes.iter_mut().find(|v| v.0 == transaction.player) {
                        v.1 = v.1.saturating_add(interval);
                    } else {
                        t.bribes.push((transaction.player, interval));
                    }
                    if t.muster
                        .is_some_and(|m| m.target.owner == transaction.player)
                        || t.expedition
                            .as_ref()
                            .is_some_and(|e| e.target.owner == transaction.player)
                    {
                        t.muster = None;
                        t.expedition = None;
                    }
                }
                ClanDeal::Incite(target) => t.rampage_target = Some(target),
                _ => {}
            }
        }
    }
    pub fn form_clan(
        &mut self,
        id: TribeId,
        conversion_points: i32,
        best_units: [Option<c6_core::UnitKind>; 6],
    ) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.clan = Some(Clan {
                conversion_points,
                best_units,
                ..Clan::default()
            });
        }
    }
    pub fn set_clan_conversion_points(&mut self, id: TribeId, points: i32) {
        if let Some(t) = self
            .state
            .tribes
            .get_mut(id.index())
            .and_then(|t| t.clan.as_mut())
        {
            t.conversion_points = points;
        }
    }
    pub fn set_clan_conversion_enabled(&mut self, id: TribeId, enabled: bool) {
        self.set_clan_conversion_points(id, if enabled { 0 } else { -1 });
    }
    pub fn change_clan_conversion_points(&mut self, id: TribeId, delta: i32) {
        if let Some(t) = self
            .state
            .tribes
            .get_mut(id.index())
            .and_then(|t| t.clan.as_mut())
        {
            t.change_conversion_points(delta);
        }
    }
    pub fn set_clan_steal_cooldown(&mut self, id: TribeId, cooldown: i32) {
        if let Some(c) = self
            .state
            .tribes
            .get_mut(id.index())
            .and_then(|t| t.clan.as_mut())
        {
            c.steal_cooldown = cooldown;
        }
    }
    pub fn record_clan_raid(&mut self, id: TribeId, actor: PlayerId, turn: u32) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if let Some(c) = t.clan.as_mut() {
                c.change_conversion_points(-c6_rules::barbarians::ClanKind::RAID_CONVERSION_LOSS);
            }
            t.clan_raids.push((actor, turn));
        }
    }

    pub fn record_clan_stolen_tech(&mut self, id: TribeId, tech: c6_core::TechKind) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if let Some(c) = t.clan.as_mut() {
                c.stolen.insert(tech.index());
            }
            t.theft_order.push(tech);
        }
    }
    pub fn record_clan_technology_theft(
        &mut self,
        id: TribeId,
        tech: c6_core::TechKind,
        cooldown: i32,
    ) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if let Some(c) = t.clan.as_mut() {
                c.stolen.insert(tech.index());
                c.steal_cooldown = cooldown;
            }
            t.theft_order.push(tech);
        }
    }
    pub fn clear_clan_stolen_tech(&mut self, id: TribeId) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if let Some(c) = t.clan.as_mut() {
                c.stolen = c6_core::BitMask128::default();
            }
        }
    }

    pub fn claim_clan_unit(&mut self, id: TribeId, unit: c6_core::UnitKind) {
        if let Some(c) = self
            .state
            .tribes
            .get_mut(id.index())
            .and_then(|t| t.clan.as_mut())
        {
            c.claims.insert(unit.index());
        }
    }
}
