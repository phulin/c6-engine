use super::*;
use crate::Tribe;
use c6_core::TribeId;
use c6_rules::barbarians::TribeName;

impl WorldMut<'_> {
    pub fn start_tribe(&mut self, camp: PlotId, name: TribeName) -> Option<TribeId> {
        let site = self
            .state
            .camps
            .iter_mut()
            .find(|c| c.plot == camp && c.tribe.is_none())?;
        let tribe = TribeId::from_index(self.state.tribes.len());
        self.state.tribes.push(Tribe {
            name,
            camp,
            alive: true,
            defender: UnitId::NONE,
            scout: UnitId::NONE,
            boldness: 0,
            military_count: 0,
            military_turns: 0,
            scout_turns: 0,
            report: None,
            delivered: Vec::new(),
            muster: None,
            needed: [0; 4],
            last_recruit: None,
        });
        site.tribe = Some(tribe);
        self.deltas.push(Delta::CampsChanged);
        self.deltas.push(Delta::TribeChanged { tribe });
        Some(tribe)
    }

    pub(super) fn cancel_tribe_targets(&mut self, city: CityId) {
        for (i, t) in self.state.tribes.iter_mut().enumerate() {
            let mut changed = false;
            if t.report.is_some_and(|r| r.city == city) {
                t.report = None;
                changed = true;
            }
            if t.muster.is_some_and(|m| m.target.city == city) {
                t.muster = None;
                changed = true;
            }
            let before = t.delivered.len();
            t.delivered.retain(|r| r.city != city);
            if changed || before != t.delivered.len() {
                self.deltas.push(Delta::TribeChanged {
                    tribe: TribeId::from_index(i),
                });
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
        self.deltas.push(Delta::RaidCooldownChanged { target });
    }

    pub fn edit_tribe(&mut self, tribe: TribeId, edit: impl FnOnce(&mut Tribe)) {
        if let Some(t) = self.state.tribes.get_mut(tribe.index()) {
            edit(t);
            self.deltas.push(Delta::TribeChanged { tribe });
        }
    }
}
