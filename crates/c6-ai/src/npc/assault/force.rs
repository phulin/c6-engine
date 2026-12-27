//! Attack Enemy City and Attack Walled City share an initial rally and
//! then lock the controller. Team minimums are admission tests only.
use super::*;
use crate::npc::{MinorSeat, NpcOperation, production::Military};
use c6_core::{UnitId, UnitKind};
use c6_rules::{AttackMode, Domain, UnitClass};
use c6_sim::movement::SpatialQueries;
use c6_state::Unit;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssaultStage {
    Assemble,
    March(u32),
    Attack,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssaultForce {
    pub proposal: AssaultProposal,
    pub home: CityId,
    pub units: Vec<UnitId>,
    pub stage: AssaultStage,
    request: Option<UnitKind>,
    waiting: u8,
}

impl AssaultType {
    pub(in crate::npc) fn siege(self) -> bool {
        matches!(self, Self::Siege | Self::WartimeSiege)
    }

    // Half-units of the lower historical melee maximum.
    fn advantage(self, ongoing: bool) -> i32 {
        let (initial, reinforcement) = match self {
            Self::Early => (3, 6),
            Self::Wartime => (1, 6),
            Self::Siege => (4, 8),
            Self::WartimeSiege => (2, 12),
        };
        if ongoing { reinforcement } else { initial }
    }
}

#[derive(Clone, Copy, Default)]
struct Roles {
    melee: usize,
    ranged: usize,
    combat: usize,
    artillery: usize,
    support: usize,
    leader: usize,
}

impl Roles {
    fn of(v: &PlayerView<'_>, kind: UnitKind) -> Self {
        let d = v.rules().unit(kind);
        if d.domain != Domain::Land {
            return Self::default();
        }
        let combat = d.is_combat() && d.promotion_class != UnitClass::Recon;
        let artillery = d.bombard > 0;
        Self {
            melee: usize::from(combat && d.ranged == 0 && !artillery),
            ranged: usize::from(d.ranged > 0 || artillery),
            combat: usize::from(combat),
            artillery: usize::from(artillery),
            support: usize::from(d.flags.ram || d.flags.siege_tower || d.flags.anti_air_class),
            leader: usize::from(kind == v.stock_ids().great_general),
        }
    }
    fn add(&mut self, r: Self) {
        self.melee += r.melee;
        self.ranged += r.ranged;
        self.combat += r.combat;
        self.artillery += r.artillery;
        self.support += r.support;
        self.leader += r.leader;
    }
    fn admits(self, r: Self, siege: bool) -> bool {
        (r.combat + r.ranged + r.leader > 0 || siege && r.support > 0)
            && (self.combat < 16 || r.combat == 0)
            && (siege || self.ranged < 3 || r.ranged == 0)
            && (self.artillery < 3 || r.artillery == 0)
            && (self.leader < 1 || r.leader == 0)
            && (self.support < 2 || r.support == 0)
    }
    fn minimums(self, siege: bool) -> [usize; 4] {
        [
            2usize.saturating_sub(self.melee),
            usize::from(siege && self.ranged == 0),
            5usize.saturating_sub(self.combat),
            usize::from(siege && self.artillery + self.support == 0),
        ]
    }
    fn contributes(self, index: usize) -> bool {
        [
            self.melee,
            self.ranged,
            self.combat,
            self.artillery + self.support,
        ][index]
            > 0
    }
}

fn strength(v: &PlayerView<'_>, id: UnitId) -> i32 {
    [AttackMode::Melee, AttackMode::Ranged]
        .into_iter()
        .filter_map(|m| v.observed_weapon(id, m))
        .max()
        .unwrap_or(0)
}

impl AssaultForce {
    pub(in crate::npc) fn locked(&self) -> bool {
        self.stage != AssaultStage::Assemble
    }
    pub(in crate::npc) fn refresh(&mut self, v: &PlayerView<'_>) -> bool {
        let p = self.proposal;
        if !v.is_at_war(p.enemy)
            || v.own_city(self.home).is_none_or(|c| c.plot != p.rally)
            || v.own_city(p.target).is_some()
            || v.is_visible(p.plot)
                && !v
                    .iter_visible_foreign_cities()
                    .any(|c| c.id == p.target && c.owner == p.enemy && c.plot == p.plot)
        {
            return false;
        }
        self.units.retain(|&id| v.own_unit(id).is_some());
        !self.locked() || !self.units.is_empty()
    }

    // IsTargetValid retains a simple assault against newly completed
    // walls only if the team can breach them. This test uses the same
    // observed combat forecasts as deployment.
    fn can_breach(&self, v: &PlayerView<'_>) -> bool {
        let p = self.proposal.plot;
        let Some(site) = v.assault_site(p) else {
            return !v.is_visible(p);
        };
        let mut half = 0;
        let mut walls = 0;
        let mut garrison = 0;
        for &id in &self.units {
            let Some(u) = v.own_unit(id) else { continue };
            let d = v.rules().unit(u.kind);
            if site.allows_support && (d.flags.ram || d.flags.siege_tower) {
                return true;
            }
            let Some(a) = [AttackMode::Bombard, AttackMode::Ranged, AttackMode::Melee]
                .into_iter()
                .find_map(|m| v.projected_attack(id, m, p))
            else {
                continue;
            };
            let f = a.forecast;
            let damage = f.defender_damage.max(f.wall_damage);
            walls += f.wall_damage;
            garrison += f.defender_damage;
            if damage >= 20 {
                return true;
            }
            if damage >= 10 {
                half += 1;
                if half > 1 {
                    return true;
                }
            } else if walls > 40 || garrison > 20 {
                return true;
            }
        }
        false
    }

    fn roles(&self, v: &PlayerView<'_>) -> Roles {
        let mut current = Roles::default();
        for u in self.units.iter().filter_map(|&id| v.own_unit(id)) {
            current.add(Roles::of(v, u.kind))
        }
        current
    }
    fn power(&self, v: &PlayerView<'_>, domain: Domain) -> i32 {
        self.units
            .iter()
            .filter_map(|&id| v.own_unit(id))
            .filter(|u| v.rules().unit(u.kind).domain == domain)
            .map(|u| strength(v, u.id) - i32::from(Unit::MAX_HP - u.hp) / 10)
            .sum()
    }

    fn recruit(
        &mut self,
        v: &PlayerView<'_>,
        pool: &mut Vec<UnitId>,
        enemy: i32,
        base: i32,
        coastal: bool,
    ) -> bool {
        let siege = self.proposal.operation.siege();
        let required = |ongoing| enemy + self.proposal.operation.advantage(ongoing) * base / 2;
        let counts = self.roles(v);
        let needs = counts.minimums(siege);
        let ongoing = self.locked();
        if !ongoing && needs == [0; 4] && self.power(v, Domain::Land) >= required(false) {
            return true;
        }
        let unit = |id| v.own_unit(id).unwrap();
        let distance = |&id: &UnitId| v.distance(self.proposal.rally, unit(id).plot);
        let mut choices = pool
            .iter()
            .copied()
            .filter_map(|id| {
                let r = Roles::of(v, unit(id).kind);
                counts.admits(r, siege).then_some((id, r))
            })
            .collect::<Vec<_>>();
        let mut selected = Vec::new();
        let mut enough = true;
        // Each role sees the same input pool. Duplicate selections add
        // strength in RecruitToStrength, but AssignToTeam stores one ID.
        for (i, needed) in needs.into_iter().enumerate().filter(|(_, n)| *n > 0) {
            let mut eligible = choices
                .iter()
                .filter_map(|&(id, r)| r.contributes(i).then_some(id))
                .collect::<Vec<_>>();
            enough &= eligible.len() >= needed;
            if eligible.len() > needed {
                eligible.sort_by_key(distance)
            }
            selected.extend(eligible.into_iter().take(needed));
        }
        if enough || ongoing {
            let mut power = self
                .units
                .iter()
                .chain(&selected)
                .filter(|&&id| v.rules().unit(unit(id).kind).domain == Domain::Land)
                .map(|&id| strength(v, id))
                .sum::<i32>();
            choices.retain(|(id, _)| !selected.contains(id));
            choices.sort_by_key(|(id, _)| distance(id));
            for (id, _) in choices {
                if power >= required(ongoing) {
                    break;
                }
                selected.push(id);
                power += strength(v, id);
            }
        }
        if coastal {
            // City Naval Attack Force uses -5 for readiness. For the
            // recruitment pass GetOperationAdvantage receives a zero enemy.
            let mut power = self
                .units
                .iter()
                .filter(|&&id| v.rules().unit(unit(id).kind).domain == Domain::Sea)
                .map(|&id| strength(v, id))
                .sum::<i32>();
            let naval = enemy
                + if ongoing {
                    base * if siege { 3 } else { 2 }
                } else {
                    0
                };
            let mut ships = pool
                .iter()
                .copied()
                .filter(|&id| {
                    let d = v.rules().unit(unit(id).kind);
                    d.domain == Domain::Sea && d.is_combat()
                })
                .collect::<Vec<_>>();
            ships.sort_by_key(|&id| (distance(&id), id));
            for id in ships {
                if power >= naval {
                    break;
                }
                selected.push(id);
                power += strength(v, id);
            }
        }
        for id in selected {
            if !self.units.contains(&id) {
                self.units.push(id)
            }
        }
        pool.retain(|id| !self.units.contains(id));
        self.roles(v).minimums(siege) == [0; 4] && self.power(v, Domain::Land) >= required(false)
    }

    fn request_unit(&mut self, v: &PlayerView<'_>, military: &Military) -> bool {
        let siege = self.proposal.operation.siege();
        let counts = self.roles(v);
        let needs = counts.minimums(siege);
        let suitable = |k| {
            let r = Roles::of(v, k);
            counts.admits(r, siege)
                && (needs == [0; 4]
                    || needs
                        .iter()
                        .enumerate()
                        .any(|(i, &n)| n > 0 && r.contributes(i)))
        };
        let home = v.own_city(self.home).unwrap();
        let old = self.request;
        self.request = old
            .filter(|&k| suitable(k) && !v.player().unit_obsolete(v.rules().unit(k)))
            .or_else(|| {
                v.rules()
                    .trainable_units
                    .iter()
                    .copied()
                    .filter(|&k| {
                        let d = v.rules().unit(k);
                        d.is_combat()
                            && suitable(k)
                            && !v.player().unit_obsolete(d)
                            && v.production_cost(self.home, c6_state::ProductionItem::Unit(k))
                                .is_some()
                            && !(d.resource_upkeep > 0
                                && d.prereq_resource
                                    .and_then(|r| v.net_military_supply(r))
                                    .is_some_and(|n| n <= 0))
                    })
                    .max_by_key(|&k| {
                        let d = v.rules().unit(k);
                        (
                            military.efficiencies(v, d),
                            std::cmp::Reverse(d.collection_index),
                        )
                    })
            });
        let Some(k) = self.request else { return false };
        if old != self.request || home.active_order().and_then(|o| o.item.unit()) == Some(k) {
            self.waiting = 0
        } else if self.waiting >= if siege { 10 } else { 8 } {
            return false;
        } else {
            self.waiting += 1
        }
        true
    }
}

impl CityTargets {
    fn report(&self, p: AssaultProposal) -> Option<&Report> {
        self.reports
            .iter()
            .find(|r| r.key.owner == p.enemy && r.key.city == p.target && r.plot == p.plot)
    }
    fn resistance(
        &self,
        v: &PlayerView<'_>,
        p: AssaultProposal,
        memory: &[Sighting],
        peak: i32,
    ) -> i32 {
        let nearby = |plot| v.distance(plot, p.plot) <= 3;
        let army = memory
            .iter()
            .filter(|s| s.owner == p.enemy && s.age <= 2 && nearby(s.plot))
            .map(|s| homeland::strength(v, s))
            .sum::<i32>();
        let sites = self
            .reports
            .iter()
            .filter(|r| r.key.owner == p.enemy && nearby(r.plot))
            .map(|r| r.defense(false))
            .sum::<i32>();
        if sites > 0
            && v.iter_known_players()
                .any(|(id, k, _)| id == p.enemy && k == PlayerKind::Major)
        {
            army.max(peak) + sites
        } else {
            army + sites
        }
    }
}

impl MinorSeat {
    pub(in crate::npc) fn check_assaults(&mut self, v: &PlayerView<'_>) {
        self.operations.retain_mut(|op| match op {
            NpcOperation::Assault(f) => {
                f.refresh(v) && self.city_targets.report(f.proposal).is_some()
            }
            _ => true,
        });
        self.development.assaults.retain(|&(home, k, _)| {
            self.operations
                .iter()
                .any(|o| matches!(o,NpcOperation::Assault(f) if f.home==home && f.request==Some(k)))
        });
    }

    pub(in crate::npc) fn muster(&mut self, v: &PlayerView<'_>, q: &mut SpatialQueries<'_>) {
        use NpcOperation::*;
        self.development.assaults.clear();
        let limit = 1 + v
            .iter_known_players()
            .filter(|(_, k, war)| *k == PlayerKind::Major && *war)
            .count();
        let active = self.operations.iter().filter_map(|op| match op {
            Assault(f) => Some(f.proposal),
            _ => None,
        });
        if self.city_targets.turn == Some(v.turn())
            && let Some(p) = self.city_targets.proposal()
            && active.clone().count() < limit
            && !active.clone().any(|old| {
                old.plot == p.plot || old.enemy == p.enemy && old.operation == p.operation
            })
            && let Some((home, _)) = v.owned_cities().find(|(_, c)| c.plot == p.rally)
        {
            let mut force = AssaultForce {
                proposal: p,
                home,
                units: Vec::new(),
                stage: AssaultStage::Assemble,
                request: None,
                waiting: 0,
            };
            if force.refresh(v) {
                self.operations.push(Assault(force))
            }
        }
        if !self.operations.iter().any(|o| matches!(o, Assault(_))) {
            return;
        }
        let mut pool =
            v.owned_units()
                .filter_map(|(id, u)| {
                    (self.activation.available(id)
                        && !v.player().unit_obsolete(v.rules().unit(u.kind))
                        && !self.operations.iter().any(|op| {
                            !matches!(op, DefendHome { .. }) && op.members().contains(&id)
                        }))
                    .then_some(id)
                })
                .collect::<Vec<_>>();
        let mut assigned = Vec::new();
        self.operations.retain_mut(|op| {
            let Assault(f) = op else { return true };
            let p = f.proposal;
            let Some(report) = self.city_targets.report(p) else {
                return false;
            };
            if !p.operation.siege() && report.walled() && !f.can_breach(v) {
                return false;
            }
            let enemy = self
                .city_targets
                .resistance(v, p, &self.observations, report.peak);
            let base = i32::from(v.player().highest_melee_strength).min(report.peak);
            let previous = f.units.len();
            let ready = f.recruit(v, &mut pool, enemy, base, report.coastal);
            let land = |id: &UnitId| {
                v.own_unit(*id)
                    .filter(|u| v.rules().unit(u.kind).domain == Domain::Land)
            };
            if !f.locked() {
                if !ready {
                    let military = Military::assess(
                        v,
                        v.own_city(f.home).unwrap(),
                        &self.observations,
                        self.activation.efficiency_techs,
                    );
                    if !f.request_unit(v, &military) {
                        return false;
                    }
                    let k = f.request.unwrap();
                    let bid =
                        (p.value_q8 >> 8) * 256 * if v.rules().unit(k).bombard > 0 { 3 } else { 1 };
                    self.development.assaults.push((f.home, k, bid));
                } else if f
                    .units
                    .iter()
                    .filter_map(land)
                    .any(|u| v.distance(u.plot, p.rally) <= 2)
                {
                    f.stage = AssaultStage::March(v.turn());
                    f.request = None;
                    f.recruit(v, &mut pool, enemy, base, report.coastal);
                }
            }
            if let AssaultStage::March(start) = f.stage {
                let closest = f
                    .units
                    .iter()
                    .filter_map(land)
                    .filter(|u| !v.rules().unit(u.kind).flags.paradrop)
                    .min_by_key(|u| v.distance(u.plot, p.plot));
                if closest.is_some_and(|u| {
                    v.distance(u.plot, p.plot) <= 2
                        || f.units[..previous].contains(&u.id)
                            && q.can_reach_ring_with_moves(u.id, p.plot, 2)
                }) {
                    f.stage = AssaultStage::Attack;
                } else if v.turn().saturating_sub(start) >= v.game_speed().adjust(15) as u32 {
                    return false;
                }
            }
            assigned.extend_from_slice(&f.units);
            true
        });
        self.standing.release(&assigned);
        self.operations.retain_mut(|op| match op {
            DefendHome { units, .. } => {
                units.retain(|id| !assigned.contains(id));
                !units.is_empty()
            }
            _ => true,
        });
    }
}
