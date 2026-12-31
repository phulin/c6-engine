//! Attack Enemy City and Attack Walled City share an initial rally and
//! then lock the controller. Team minimums are admission tests only.
use super::*;
use crate::npc::{MinorSeat, NpcOperation, production::Military};
use c6_core::{UnitId, UnitKind};
use c6_rules::{AttackMode, Domain, UnitClass};
use c6_sim::state::Unit;

mod assembly;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssaultStage {
    Assemble,
    SiegeWait(u32),
    March(u32),
    Attack,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssaultForce {
    pub(in crate::npc) slot: usize,
    pub proposal: AssaultProposal,
    pub home: CityId,
    pub(in crate::npc) land_rally: PlotId,
    // The coastal condition is evaluated only when the operation starts.
    pub(in crate::npc) naval_rally: Option<PlotId>,
    pub units: Vec<UnitId>,
    pub stage: AssaultStage,
    pub(in crate::npc) request: Option<UnitKind>,
    waiting: u8,
    recruited_to_ready: bool,
    pub(in crate::npc) expired: bool,
    detached: Vec<UnitId>,
    pub(super) backup: Option<AssaultProposal>,
    pub(super) last_power: i32,
    resistance: Option<(u32, i32, i32)>,
    breach_checked: Option<u32>,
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
    bomber: usize,
    support: usize,
    siege_all: usize,
    leader: usize,
}

impl Roles {
    fn of(v: &PlayerView<'_>, kind: UnitKind) -> Self {
        let d = v.rules().unit(kind);
        if d.promotion_class == UnitClass::AirBomber {
            return Self {
                combat: 1,
                bomber: 1,
                ..Self::default()
            };
        }
        if d.domain != Domain::Land {
            return Self::default();
        }
        let combat = d.is_combat() && d.promotion_class != UnitClass::Recon;
        let artillery = d.bombard > 0;
        let robot = d.promotion_class == UnitClass::GiantDeathRobot;
        Self {
            melee: usize::from(crate::npc::land_melee(d)),
            ranged: usize::from(d.ranged > 0 || artillery),
            combat: usize::from(combat),
            artillery: usize::from(artillery),
            bomber: 0,
            // City Attack Force caps all siege support together. Medics,
            // convoys, balloons and drones can reinforce but cannot satisfy
            // SIEGE_ALL. Engineers also have the forbidden CIVILIAN role.
            support: usize::from(d.promotion_class == UnitClass::Support && !d.build_charges),
            siege_all: usize::from(
                robot || artillery || d.flags.ram || d.flags.siege_tower || d.flags.anti_air_class,
            ),
            leader: usize::from(kind == UnitKind::GreatGeneral),
        }
    }
    fn add(&mut self, r: Self) {
        self.melee += r.melee;
        self.ranged += r.ranged;
        self.combat += r.combat;
        self.bomber += r.bomber;
        self.artillery += r.artillery;
        self.support += r.support;
        self.siege_all += r.siege_all;
        self.leader += r.leader;
    }
    fn admits(self, r: Self, siege: bool) -> bool {
        (r.combat + r.ranged + r.leader > 0 || siege && r.support > 0)
            && (self.combat < 16 || r.combat == 0)
            && (siege || self.ranged < 3 || r.ranged == 0)
            && (!siege || self.bomber == 0 || r.bomber == 0)
            && (self.artillery < 3 || r.artillery == 0)
            && (self.leader < 1 || r.leader == 0)
            && (self.support < 2 || r.support == 0)
    }
    fn minimums(self, siege: bool) -> [usize; 4] {
        [
            2usize.saturating_sub(self.melee),
            usize::from(siege && self.ranged == 0),
            5usize.saturating_sub(self.combat),
            usize::from(siege && self.siege_all == 0),
        ]
    }
    fn contributes(self, index: usize) -> bool {
        [self.melee, self.ranged, self.combat, self.siege_all][index] > 0
    }
}

fn strength(v: &PlayerView<'_>, id: UnitId) -> i32 {
    if let Some(d) = v.own_unit(id).map(|u| v.rules().unit(u.kind))
        && d.domain == Domain::Air
    {
        return i32::from(d.melee);
    }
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
            || v.own_city(p.target).is_some()
            || v.is_visible(p.plot)
                && !v
                    .iter_visible_foreign_cities()
                    .any(|c| c.id == p.target && c.owner == p.enemy && c.plot == p.plot)
        {
            return false;
        }
        self.units.retain(|&id| v.own_unit(id).is_some());
        true
    }

    fn change_target(&mut self, v: &PlayerView<'_>, reports: &CityTargets) -> bool {
        let Some(next) = self.backup.take() else {
            return false;
        };
        if reports.report(next).is_none() || next.enemy != self.proposal.enemy {
            return false;
        }
        // SwitchToBackupTarget changes both team points. The trigger value,
        // recruiting city, locked roster and march clock belong to the tree.
        let trigger = self.proposal.value_q8;
        let locked = self.locked();
        self.detached.retain(|&id| {
            !locked
                && v.own_unit(id).is_some_and(|u| {
                    if v.rules().unit(u.kind).domain == Domain::Sea {
                        self.naval_rally == Some(next.rally)
                    } else {
                        self.land_rally == next.rally
                    }
                })
        });
        self.land_rally = next.rally;
        self.naval_rally = self.naval_rally.map(|_| next.rally);
        self.proposal = next;
        self.proposal.value_q8 = trigger;
        self.breach_checked = None;
        self.refresh(v)
    }

    fn valid(&mut self, v: &PlayerView<'_>, reports: &CityTargets) -> bool {
        if !self.refresh(v) || reports.report(self.proposal).is_none() {
            return self.change_target(v, reports);
        }
        if reports.started == Some(v.turn())
            && !self.proposal.operation.siege()
            && self.breach_checked != Some(v.turn())
            && (reports.report(self.proposal).unwrap().walled()
                || v.iter_visible_foreign_cities()
                    .any(|c| c.id == self.proposal.target && c.outer_hp > 0))
        {
            self.breach_checked = Some(v.turn());
            if !self.can_breach(v) {
                return self.change_target(v, reports);
            }
        }
        true
    }

    // Operation Change Target nodes 35 and 42/43. Failure modifiers
    // below -5 cancel the whole resistance, not five melee units.
    fn outmatched(&self, opposition: i32, base: i32, turn: u32) -> bool {
        if self.backup.is_none() || opposition <= 0 {
            return false;
        }
        let adjustment = match self.stage {
            AssaultStage::SiegeWait(start) if turn >= start + 2 => -base >> 1,
            AssaultStage::Assemble | AssaultStage::SiegeWait(_) => return false,
            AssaultStage::March(_) => -base >> 1,
            AssaultStage::Attack => -2 * base,
        };
        self.last_power < opposition + adjustment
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
            .filter(|u| (v.rules().unit(u.kind).domain == Domain::Sea) == (domain == Domain::Sea))
            .map(|u| strength(v, u.id) - i32::from(Unit::MAX_HP - u.hp) / 10)
            .sum()
    }

    fn recruit(
        &mut self,
        v: &PlayerView<'_>,
        pool: &mut Vec<UnitId>,
        enemy: i32,
        base: i32,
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
        let distance = |&id: &UnitId| v.distance(self.land_rally, unit(id).plot);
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
                .filter(|&&id| v.rules().unit(unit(id).kind).domain != Domain::Sea)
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
        if let Some(rally) = self.naval_rally {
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
                    d.domain == Domain::Sea
                        && (d.is_combat()
                            || unit(id).kind == UnitKind::GreatAdmiral
                                && !self
                                    .units
                                    .iter()
                                    .any(|&id| unit(id).kind == UnitKind::GreatAdmiral))
                })
                .collect::<Vec<_>>();
            // The naval team receives the ID-sorted remainder of the land pool.
            ships.sort_by_key(|&id| (v.distance(rally, unit(id).plot), id));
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

    fn request_unit(
        &mut self,
        v: &PlayerView<'_>,
        military: &Military,
        contracts: &crate::npc::Contracts,
    ) -> bool {
        let siege = self.proposal.operation.siege();
        let counts = self.roles(v);
        let needs = counts.minimums(siege);
        // GetBestUnitWith uses missing tags in requirement order, then
        // all satisfied tags once the minimums are met. SIEGE_SUPPORT is
        // active only with artillery and has priority over SIEGE_ALL.
        let preference = |k| {
            let r = Roles::of(v, k);
            let mut caps = counts;
            if caps.artillery == 0 {
                caps.support = 0;
            }
            if !caps.admits(r, siege) {
                return None;
            }
            if needs != [0; 4] {
                return needs
                    .iter()
                    .enumerate()
                    .any(|(i, &n)| n > 0 && r.contributes(i))
                    .then_some(false);
            }
            if r.support > 0 && counts.artillery == 0 && r.siege_all == 0 {
                return None;
            }
            Some(siege && counts.artillery > 0 && r.support > 0)
        };
        let old = self.request;
        self.request = military.reinforcement(v, self.proposal.enemy, old, preference);
        let Some(k) = self.request else { return false };
        if old != self.request || contracts.working(self.slot, k) {
            self.waiting = 0
        } else {
            self.waiting += 1
        }
        true
    }
}

impl CityTargets {
    fn report(&self, p: AssaultProposal) -> Option<&Report> {
        self.reports.iter().find(|r| {
            r.key.owner == p.enemy
                && r.key.city == p.target
                && r.generation == p.generation
                && r.plot == p.plot
        })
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
        let mut selected = Vec::new();
        self.operations.retain_mut(|op| {
            let NpcOperation::Assault(f) = op else {
                return true;
            };
            // Update opposition before IsTargetValid can consume the backup.
            if f.backup.is_some()
                && let Some(report) = self.city_targets.report(f.proposal)
            {
                let opposition =
                    self.city_targets
                        .resistance(v, f.proposal, &self.observations, report.peak);
                f.resistance = Some((
                    v.turn(),
                    opposition,
                    i32::from(v.player().highest_melee_strength).min(report.peak),
                ));
            }
            if !f.valid(v, &self.city_targets) || selected.contains(&f.proposal.plot) {
                self.activation.retire_assault(&f.units);
                return false;
            }
            selected.push(f.proposal.plot);
            true
        });
        self.activation.defense.review_assaults(&self.operations);
        self.review_training(v);
    }

    // UpdateOps starts the winning tree before UpgradeUnits. Recruitment
    // waits for priority three, after defense has borrowed and released units.
    pub(in crate::npc) fn start_assault(&mut self, v: &PlayerView<'_>) {
        use NpcOperation::*;
        if self.city_targets.started == Some(v.turn()) {
            return;
        }
        self.city_targets.started = Some(v.turn());
        let active = self
            .operations
            .iter()
            .filter(|op| matches!(op, Assault(_)))
            .count();
        let bid = self
            .city_targets
            .proposal()
            .filter(|_| self.city_targets.turn == Some(v.turn()) && active == 0);
        if self.start_patrol(v, bid.map(|p| p.odds())) {
            return;
        }
        if let Some(p) = bid
            && !self
                .operations
                .iter()
                .any(|op| matches!(op, Assault(f) if f.proposal.plot == p.plot))
            && let Some((home, _)) = v.owned_cities().find(|(_, c)| c.plot == p.rally)
        {
            let mut force = AssaultForce {
                slot: self.controllers.create(),
                proposal: p,
                home,
                land_rally: p.rally,
                naval_rally: self
                    .city_targets
                    .report(p)
                    .filter(|r| r.coastal)
                    .map(|_| p.rally),
                units: Vec::new(),
                stage: AssaultStage::Assemble,
                request: None,
                waiting: 0,
                recruited_to_ready: false,
                expired: false,
                detached: Vec::new(),
                backup: None,
                last_power: 0,
                resistance: None,
                breach_checked: None,
            };
            if force.valid(v, &self.city_targets) {
                let operation = Assault(force);
                self.activation.defense.add_assault(&operation);
                self.operations.push(operation);
            }
        }
    }

    pub(in crate::npc) fn schedule_assaults(&mut self, v: &PlayerView<'_>) -> Vec<usize> {
        use NpcOperation::*;
        self.start_assault(v);
        self.check_assaults(v);

        // Check surviving teams after higher-priority relief has borrowed
        // its units. A backup search used the previous recorded strength.
        let mut reserved = Vec::new();
        self.operations.retain_mut(|op| {
            let Assault(f) = op else { return true };
            f.last_power = f.power(v, Domain::Land) + f.power(v, Domain::Sea);
            if let Some(b) = f.backup {
                let (_, opposition, base) = f.resistance.unwrap();
                if reserved.contains(&b.plot) {
                    f.backup = None;
                } else if f.outmatched(opposition, base, v.turn())
                    && !f.change_target(v, &self.city_targets)
                {
                    return false;
                }
            }
            reserved.push(f.proposal.plot);
            true
        });
        let mut slots = self
            .operations
            .iter_mut()
            .filter_map(|o| {
                let Assault(f) = o else { return None };
                if f.backup.is_some_and(|b| reserved.contains(&b.plot)) {
                    f.backup = None;
                }
                Some(f.slot)
            })
            .collect::<Vec<_>>();
        slots.sort_unstable();
        slots
    }

    pub(in crate::npc) fn muster(&mut self, v: &PlayerView<'_>, slot: usize) {
        use NpcOperation::*;
        let mut pool =
            v.units_in_slot_order()
                .filter_map(|(id, u)| {
                    (self.activation.available(id)
                        && self.controllers.refit_owner(id).is_none()
                        && !self
                            .patrols
                            .iter()
                            .flatten()
                            .any(|t| t.members.contains(&id))
                        && !v.player().unit_obsolete(v.rules().unit(u.kind))
                        && !self.operations.iter().any(|op| {
                            !matches!(op, DefendHome { .. }) && op.members().contains(&id)
                        }))
                    .then_some(id)
                })
                .collect::<Vec<_>>();
        // ReleaseUnits offers unprocessed singles from lower-valued,
        // unlocked peers at the same request priority, after free units.
        let Some(value) = self.operations.iter().find_map(|op| match op {
            Assault(f) if f.slot == slot => Some(f.proposal.value_q8 >> 8),
            _ => None,
        }) else {
            return;
        };
        let mut offers = self
            .operations
            .iter()
            .filter_map(|op| match op {
                Assault(f) if !f.locked() && f.proposal.value_q8 >> 8 < value => Some(&f.units),
                _ => None,
            })
            .flatten()
            .copied()
            // ReleaseUnits lets a priority-three request borrow ships from
            // a priority-two fleet. The camp is a peer and must lose on value.
            .chain(
                self.patrols
                    .iter()
                    .enumerate()
                    .filter_map(|(i, t)| {
                        let t = t.as_ref()?;
                        (i == 1 || t.value < value).then_some(&t.members)
                    })
                    .flatten()
                    .copied(),
            )
            // Triggered trees have zero present value and allow recruiting.
            .chain(
                self.controllers
                    .refitting
                    .iter()
                    .filter_map(|&(_, id)| (value > 0).then_some(id)),
            )
            .filter(|&id| {
                self.activation.available(id)
                    && v.own_unit(id).is_some_and(|u| {
                        u.escort.is_none() && !v.player().unit_obsolete(v.rules().unit(u.kind))
                    })
            })
            .collect::<Vec<_>>();
        offers.sort_unstable();
        self.activation.recruit_detach.clear();
        let mut assigned = Vec::new();
        self.operations.retain_mut(|op| {
            let Assault(f) = op else { return true };
            if f.slot != slot {
                return true;
            }
            let p = f.proposal;
            let Some(report) = self.city_targets.report(p) else {
                return false;
            };
            let (enemy, base) = match f.resistance.take() {
                Some((turn, enemy, base)) if turn == v.turn() => (enemy, base),
                _ => (
                    self.city_targets
                        .resistance(v, p, &self.observations, report.peak),
                    i32::from(v.player().highest_melee_strength).min(report.peak),
                ),
            };
            f.advance_rallies(v);
            let previous = f.units.len();
            if let AssaultStage::SiegeWait(turn) = f.stage
                && v.turn() >= turn + 2
            {
                f.stage = AssaultStage::March(v.turn());
            }
            // ContractManagerDecorator precedes Recruit Units. A new
            // candidate cannot rescue an expired accepted request.
            if let Some(k) = f.request
                && !self.development.working(f.slot, k)
                && f.waiting >= if p.operation.siege() { 10 } else { 8 }
                && (f.roles(v).minimums(p.operation.siege()) != [0; 4]
                    || f.power(v, Domain::Land) < enemy + p.operation.advantage(false) * base / 2)
            {
                return false;
            }
            let mut ready = matches!(f.stage, AssaultStage::SiegeWait(_))
                || f.recruit(v, &mut pool, enemy, base);
            self.activation.assign_recruits(v, &f.units, previous);
            if !offers.is_empty() && !matches!(f.stage, AssaultStage::SiegeWait(_)) {
                ready = f.recruit(v, &mut offers, enemy, base);
            }
            if f.locked() && f.units.is_empty() && !matches!(f.stage, AssaultStage::SiegeWait(_)) {
                return false;
            }
            if f.units.len() != previous {
                f.advance_rallies(v);
            }
            let mut ongoing = |f: &mut AssaultForce, activation: &mut crate::npc::Activation| {
                let assembled = f.units.len();
                f.recruit(v, &mut pool, enemy, base);
                activation.assign_recruits(v, &f.units, assembled);
                if !offers.is_empty() {
                    f.recruit(v, &mut offers, enemy, base);
                }
                if f.units.len() != assembled {
                    f.advance_rallies(v);
                }
            };
            if !f.locked() {
                let paired = !p.operation.siege() || self.activation.match_siege(v, f);
                let rallied = f.rallied(v, previous);
                // RecruitUnits writes the production request before testing
                // its persistent RecruitedToReady flag. Only a wiped roster
                // loses that success when the sequence restarts.
                if f.recruited_to_ready && f.units.is_empty() {
                    return false;
                }
                f.recruited_to_ready |= ready;
                ready = f.recruited_to_ready;
                if !ready || !paired || !rallied {
                    let Some(city) = v
                        .own_city(f.home)
                        .or_else(|| v.owned_cities().next().map(|(_, c)| c))
                    else {
                        return false;
                    };
                    let military = Military::assess(
                        v,
                        city,
                        &self.observations,
                        self.activation.efficiency_techs,
                    );
                    if !f.request_unit(v, &military, &self.development) {
                        if !ready {
                            return false;
                        }
                    } else {
                        let k = f.request.unwrap();
                        let bid = (p.value_q8 >> 8)
                            * 256
                            * if v.rules().unit(k).bombard > 0 { 3 } else { 1 };
                        let requests = &mut self.development.assaults;
                        requests.retain(|r| r.slot != slot || r.airstrike.is_some() || r.kind == k);
                        if !requests
                            .iter()
                            .any(|r| r.slot == slot && r.airstrike.is_none())
                        {
                            requests.push(crate::npc::production::Request {
                                slot,
                                kind: k,
                                bid,
                                airstrike: None,
                            });
                        }
                    }
                } else {
                    f.request = None;
                }
                if ready && paired && rallied {
                    f.detached.clear();
                    if p.operation.siege() {
                        f.stage = AssaultStage::SiegeWait(v.turn());
                    } else {
                        f.stage = AssaultStage::March(v.turn());
                        ongoing(f, &mut self.activation);
                    }
                }
            }
            if let AssaultStage::March(start) = f.stage {
                if f.arrived(v, &self.activation, previous) {
                    f.stage = AssaultStage::Attack;
                    ongoing(f, &mut self.activation);
                } else if v.turn().saturating_sub(start) >= v.game_speed().adjust(15) as u32 {
                    f.expired = true;
                }
            }
            f.last_power = f.power(v, Domain::Land) + f.power(v, Domain::Sea);
            assigned.extend_from_slice(&f.units);
            true
        });
        self.review_training(v);
        self.controllers
            .refitting
            .retain(|(_, id)| !assigned.contains(id));
        self.standing.release(&assigned);
        for t in self.patrols.iter_mut().flatten() {
            t.members.retain(|id| !assigned.contains(id));
        }
        self.operations.retain_mut(|op| match op {
            Assault(other) if other.slot != slot => {
                other.units.retain(|id| !assigned.contains(id));
                true
            }
            DefendHome { units, .. } => {
                units.retain(|id| !assigned.contains(id));
                !units.is_empty()
            }
            _ => true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn siege_support_capacity_is_distinct_from_the_required_siege_role() {
        let sim = Simulator::new_stock(Default::default()).unwrap();
        let v = PlayerView::from_simulator(&sim, PlayerId::new(2)).unwrap();
        let mut counts = Roles::default();
        let ram = Roles::of(&v, UnitKind::BatteringRam);
        assert!(!counts.admits(Roles::of(&v, UnitKind::MilitaryEngineer), true));
        for name in ["medic", "supply_convoy", "observation_balloon", "drone"] {
            let kind = v.rules().units.iter().find(|u| u.key == name).unwrap().kind;
            let role = Roles::of(&v, kind);
            assert!(counts.admits(role, true));
            assert!(!counts.admits(role, false));
            assert!(!role.contributes(3));
            counts.add(role);
            assert_eq!(counts.minimums(true)[3], 1);
            if counts.support == 2 {
                assert!(!counts.admits(ram, true));
                counts = Roles::default();
            }
        }
        counts.add(ram);
        assert_eq!(counts.minimums(true)[3], 0);
    }
}
