//! Spy roster changes and displacement on changes of sovereignty.
use super::{Delta, WorldMut};
use crate::espionage::{Mission, Station};
use c6_core::{CityId, PlayerId};

impl WorldMut<'_> {
    /// ArmyKnowledge removes an entry on the tick after it reaches age 21.
    /// Observations during production and combat do not age other entries.
    pub fn observe_armies(&mut self, player: PlayerId, ids: &[c6_core::UnitId], activation: bool) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        if !p.alive || p.kind != crate::PlayerKind::Major {
            return;
        }
        let reports = &mut p.espionage.armies;
        let mut changed = activation && !reports.is_empty();
        if changed {
            reports.retain_mut(|report| {
                if report.age >= 21 {
                    return false;
                }
                report.age += 1;
                true
            });
        }
        for &unit in ids {
            let Some(u) = self.state.units.get(unit) else {
                continue;
            };
            let key = (unit, u.owner, u.kind);
            match reports.binary_search_by_key(&key, |r| (r.unit, r.owner, r.kind)) {
                Ok(i) => {
                    changed |= reports[i].age != 0;
                    reports[i].age = 0;
                }
                Err(i) => {
                    reports.insert(
                        i,
                        crate::espionage::ArmyReport {
                            unit,
                            owner: u.owner,
                            kind: u.kind,
                            age: 0,
                        },
                    );
                    changed = true;
                }
            }
        }
        if changed {
            self.deltas.push(Delta::ArmyReportsChanged { player });
        }
    }

    pub fn forget_army(&mut self, defeated: PlayerId) {
        for (player, p) in self.state.players.iter_mut() {
            let reports = &mut p.espionage.armies;
            let old = reports.len();
            reports.retain(|r| r.owner != defeated && player != defeated);
            if old != reports.len() {
                self.deltas.push(Delta::ArmyReportsChanged { player });
            }
        }
    }

    pub fn add_spy_sources(&mut self, player: PlayerId, owner: PlayerId, city: CityId, until: u32) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        p.espionage.sources.retain(|&(_, at, _)| at != city);
        p.espionage.sources.push((owner, city, until));
        self.deltas.push(Delta::EspionageChanged { player });
    }

    pub fn expire_spy_sources(&mut self, player: PlayerId) {
        let turn = self.state.turn;
        if let Some(p) = self.state.players.get_mut(player)
            && p.espionage.needs_expiry(turn)
        {
            p.espionage.sources.retain(|&(_, _, until)| until > turn);
            self.deltas.push(Delta::EspionageChanged { player });
        }
    }

    pub fn edit_spies(
        &mut self,
        player: PlayerId,
        update: impl FnOnce(&mut Vec<Option<crate::espionage::Spy>>),
    ) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        update(&mut p.espionage.spies);
        self.deltas.push(Delta::EspionageChanged { player });
    }

    /// On-map spies flee immediately. Agents still in transit check their
    /// destination separately at the start of their owner's turn.
    fn displace_spies(&mut self, mut affected: impl FnMut(PlayerId, Station) -> bool) {
        for (id, player) in self.state.players.iter_mut() {
            let mut changed = false;
            for entry in &mut player.espionage.spies {
                let Some(agent) = entry.as_mut() else {
                    continue;
                };
                let Some(post) = agent.station else { continue };
                if post
                    .assignment
                    .is_some_and(|job| job.mission == Mission::Travel)
                    || !affected(id, post)
                {
                    continue;
                }
                changed = true;
                agent.escape = None;
                if player.capital.is_none() {
                    *entry = None;
                } else {
                    agent.station = Some(Station {
                        city: player.capital,
                        owner: id,
                        assignment: None,
                    });
                }
            }
            if changed {
                self.deltas.push(Delta::EspionageChanged { player: id });
            }
        }
    }

    pub(super) fn expel_city_spies(&mut self, city: CityId) {
        self.displace_spies(|_, post| post.city == city);
    }
    pub(super) fn expel_allied_spies(&mut self, a: PlayerId, b: PlayerId) {
        self.displace_spies(|id, post| {
            (id == a && post.owner == b) || (id == b && post.owner == a)
        });
    }
}
