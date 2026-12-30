use super::WorldMut;
use crate::state::{Clan, ClanTransaction, Expedition, ExpeditionProgress, Muster, ScoutReport};
use c6_core::{PlayerId, TribeId, UnitId};
use c6_rules::barbarians::{ClanDeal, TribeKind, TribeName};
impl WorldMut<'_> {
    pub fn set_tribe_scout(&mut self, id: TribeId, scout: UnitId) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.scout = scout;
        }
    }
    pub fn set_tribe_defender(&mut self, id: TribeId, defender: UnitId) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.defender = defender;
        }
    }
    pub fn set_tribe_name(&mut self, id: TribeId, name: TribeName) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.name = name;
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
        }
    }
    pub fn change_tribe_raid_score(&mut self, id: TribeId, delta: i32) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.raid_score = t.raid_score.saturating_add(delta);
        }
    }
    pub fn set_tribe_report(&mut self, id: TribeId, report: Option<ScoutReport>) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if report.is_some() && report != t.report {
                self.state.placements.barbarian_sequence += 1;
                t.report_sequence = self.state.placements.barbarian_sequence;
            }
            t.report = report;
        }
    }
    pub fn clear_tribe_report(&mut self, id: TribeId) {
        self.set_tribe_report(id, None);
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
            t.members.insert(0, unit);
        }
    }
    pub fn set_tribe_expedition_progress(&mut self, id: TribeId, progress: ExpeditionProgress) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if let Some(e) = &mut t.expedition {
                e.progress = progress;
            }
        }
    }
    pub fn remove_tribe_expedition_member(&mut self, id: TribeId, unit: UnitId, turn: u32) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            if let Some(e) = &mut t.expedition {
                e.members.retain(|&u| u != unit);
                if e.members.is_empty() {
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
            if needed == [0; 4] && !members.is_empty() {
                t.expedition = Some(Expedition {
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
                    t.muster = Some(m);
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
            if t.scout == loser {
                t.report = None;
                t.scout = UnitId::NONE;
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
        scout: UnitId,
        scout_turns: u8,
        military_count: i32,
        military_turns: u16,
        boldness_delta: i32,
    ) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.boldness += boldness_delta;
            t.needed = needed;
            t.scout = scout;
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
    pub fn set_tribe_needed(&mut self, id: TribeId, needed: [u8; 4]) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.needed = needed;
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
    pub fn add_clan_theft(&mut self, id: TribeId, tech: c6_core::TechKind) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.theft_order.push(tech);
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
    pub fn set_clan_claimed_unit(&mut self, id: TribeId, unit: UnitId) {
        if let Some(c) = self
            .state
            .tribes
            .get_mut(id.index())
            .and_then(|t| t.clan.as_mut())
        {
            c.claims.insert(unit.index());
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
    pub fn set_tribe_rampage_target(&mut self, id: TribeId, target: Option<PlayerId>) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.rampage_target = target;
        }
    }
    pub fn set_tribe_alive(&mut self, id: TribeId, alive: bool) {
        if let Some(t) = self.state.tribes.get_mut(id.index()) {
            t.alive = alive;
        }
    }
}
