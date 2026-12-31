use super::*;
use crate::npc::{tactics::workers, value};
use c6_rules::WorkKind;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum AssaultType {
    Early,
    Wartime,
    Siege,
    WartimeSiege,
}

/// Best self-starting WAR assault. Recruitment is a separate decision.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct AssaultProposal {
    pub enemy: PlayerId,
    pub target: CityId,
    pub(super) generation: u32,
    pub plot: PlotId,
    pub rally: PlotId,
    pub operation: AssaultType,
    pub value_q8: i32,
    odds_bits: u32,
}

impl AssaultProposal {
    pub fn odds(self) -> f32 {
        f32::from_bits(self.odds_bits)
    }

    fn expected(self) -> i64 {
        i64::from(self.value_q8) * (self.odds() * 256.) as i64 >> 8
    }
}

fn work_value(v: &PlayerView<'_>, work: &KnownWork) -> i32 {
    let (y, t) = work.kind.base_output(work.author);
    let mut flow = value::normalize(y) + t * 256;
    if matches!(work.kind, WorkKind::Artifact | WorkKind::Art) {
        // CultureAI values an incoming work by the receiving collection.
        let mut count = 0;
        let mut duplicate = false;
        for other in v.owned_cities().flat_map(|(_, c)| &c.works) {
            if let (Some(a), Some(b)) = (work.author, other.authorship)
                && a.object() == b.id.object()
            {
                count += 1;
                duplicate |= a.person == b.id.person;
            }
            if let (Some(a), Some(b)) = (work.artifact, other.artifact)
                && a.0 == b.site.oldest()
            {
                count += 1;
                duplicate |= a.1 == b.origin;
            }
        }
        if duplicate || count == 0 {
            flow /= 2;
        } else if count >= 2 {
            flow *= 2;
        }
    }
    let price = value::income(
        flow,
        v.game_speed().inverse_q8(512),
        v.game_speed().adjust(100),
    );
    let price = price - flow;
    if price > 5000 * 256 { 0 } else { price }
}

impl Report {
    pub(super) fn walled(&self) -> bool {
        self.defenses
            .iter()
            .map(|d| usize::from(d.garrison_q8 > 0) * (1 + usize::from(d.walls)))
            .sum::<usize>()
            > self.defenses.len()
    }

    pub(super) fn defense(&self, full: bool) -> i32 {
        let best = self
            .defenses
            .iter()
            .map(|d| (d.garrison_q8 >> 8) - if d.walls { 0 } else { 10 })
            .max()
            .unwrap_or(0)
            .max(0);
        if !full {
            return best;
        }
        self.defenses
            .iter()
            .map(|d| {
                if d.walls && d.garrison_q8 > 0 {
                    (best + 10) * 256
                } else {
                    d.garrison_q8
                }
            })
            .sum::<i32>()
            >> 8
    }

    fn value(&self, pressure: i32, v: &PlayerView<'_>) -> i32 {
        let capital = if self.original {
            200
        } else if self.capital {
            100
        } else {
            0
        };
        let [_, production, _, science, culture, _] = self.output;
        let mut points = 450
            + 50 * i32::from(self.population / 5)
            + capital
            + 80 * self.wonders.0.count_ones() as i32
            + 7 * (production + science + culture);
        let loyalty = 20 + (pressure >> 8);
        if loyalty <= -20 {
            points = 0;
        } else {
            points += 10 * loyalty.min(5);
            let mut penalty = loyalty;
            while penalty < -5 {
                points += 10 * penalty;
                penalty += 5;
            }
        }
        let mut q8 = points * 256 + self.works.iter().map(|w| work_value(v, w)).sum::<i32>();
        if !self.resources.is_empty() {
            let (_, cities) = v.income_and_production();
            for &k in &self.resources {
                q8 += workers::resource_at(v, k, 0, 1, cities.iter().copied(), 512, 100, None);
            }
        }
        q8
    }
}

fn army(
    v: &PlayerView<'_>,
    memory: &[Sighting],
    owner: PlayerId,
    point: PlotId,
    radius: u32,
    threshold: i32,
) -> i32 {
    memory
        .iter()
        .filter(|u| {
            let def = v.rules().unit(u.kind);
            u.owner == owner
                && u.age <= 2
                && v.distance(u.plot, point) <= radius
                && i32::from(def.melee.max(def.ranged)) >= threshold
        })
        .map(|u| homeland::strength(v, u))
        .sum()
}

// ValueManager constructs HEXVec_i directly from map x,y for the
// directional test. Only the initial support-radius test wraps at the seam.
fn offset(v: &PlayerView<'_>, from: PlotId, to: PlotId) -> [i32; 3] {
    let width = i32::from(v.map_width());
    let (a, b) = (from.index() as i32, to.index() as i32);
    let x = b % width - a % width;
    let y = b / width - a / width;
    [x, y, -x - y]
}

fn length(x: [i32; 3]) -> u32 {
    x.into_iter().map(i32::unsigned_abs).max().unwrap()
}

impl CityTargets {
    pub(in crate::npc) fn own_value(
        &self,
        v: &PlayerView<'_>,
        city: CityId,
        pressure: i32,
    ) -> Option<i32> {
        self.reports
            .iter()
            .find(|r| r.key.owner == v.actor() && r.key.city == city)
            .map(|r| r.value(pressure, v))
    }
    fn capture(&self, v: &PlayerView<'_>, memory: &[Sighting], info: &Candidate) -> i32 {
        let target = info.target;
        let owner = target.key.owner;
        let melee = i32::from(v.player().highest_melee_strength);
        let enemy_melee = info.peak;
        let mut value = target.value(info.pressure, v);
        let nearest = info
            .rallies
            .iter()
            .map(|r| r.plot)
            .min_by_key(|&p| v.distance(p, target.plot))
            .unwrap();
        let defense = target.defense(true);
        if melee > 0 {
            if defense >= melee {
                value -= 200 * (defense * 256 / melee);
            }
            let attack = offset(v, nearest, target.plot);
            for city in &self.reports {
                if city.key.owner != owner
                    || city.key == target.key
                    || v.distance(city.plot, target.plot) > length(attack)
                {
                    continue;
                }
                let support = offset(v, city.plot, target.plot);
                if attack
                    .into_iter()
                    .zip(support)
                    .map(|(a, b)| a * b)
                    .sum::<i32>()
                    > 0
                {
                    value -= 400
                        * (city.defense(false) * 256 / melee)
                        * if length(support) <= 5 { 2 } else { 1 };
                }
            }
            if melee < enemy_melee + 30 {
                let shots = self
                    .reports
                    .iter()
                    .filter(|r| r.key.owner == owner)
                    .flat_map(|r| &r.defenses)
                    .filter(|d| v.distance(d.plot, target.plot) <= 3)
                    .map(|d| d.shot.max(0))
                    .sum::<i32>();
                let local =
                    army(v, memory, owner, target.plot, 3, melee - 30) + shots + enemy_melee;
                let mut defenders = local * 256;
                if info.strength > local * 2 {
                    let distance = v.distance(nearest, target.plot) as i32;
                    defenders +=
                        info.strength * (distance * 2 * 256 / v.game_speed().adjust(25)).min(256);
                }
                if info.strength > 3 * v.player().land_military_strength || melee < enemy_melee - 15
                {
                    value >>= 2;
                }
                value -= 80 * (defenders / melee);
            }
        }
        (value + info.war_score_q8).max(0)
    }
}

fn odds(own: i32, enemy: i32, strength: i32, opposition: i32, dist: u32) -> f32 {
    let own = own.max(1);
    let enemy = enemy.max(1);
    let lead = strength - opposition;
    let base = ((lead as f32 / own.min(enemy) as f32 + 1.) * 0.5).min(0.9);
    let delay = (-lead).max(0) + (dist * 3 / 4) as i32;
    let chance = base * 0.97_f32.powf(delay as f32);
    let shift = (own - enemy) as f32 * 0.75 / 25.;
    if own < enemy {
        chance.min(1. + shift)
    } else {
        chance.max(shift.min(1.))
    }
}

impl CityTargets {
    pub(super) fn evaluate(
        &self,
        targets: &[Candidate],
        v: &PlayerView<'_>,
        memory: &[Sighting],
        search: Option<BackupSearch<'_>>,
    ) -> Option<AssaultProposal> {
        use AssaultType::*;
        let mut winner: Option<AssaultProposal> = None;
        let own = i32::from(v.player().highest_melee_strength);
        // A running operation searches outwards from the old objective
        // with its last recorded combat strength. City capture valuation
        // still measures support and pressure from the owner's cities.
        let backup = search.as_ref().map(|origin| origin.force);
        for group in targets.chunk_by(|a, b| a.target.key.owner == b.target.key.owner) {
            let mut best: [Option<AssaultProposal>; 4] = [None; 4];
            // A wall ends only the non-siege searches for this enemy.
            let mut siege_only = false;
            for info in group {
                let target = info.target;
                siege_only |= target.walled();
                let id = target.key.owner;
                if backup.is_some_and(|f| f.proposal.enemy != id) {
                    continue;
                }
                let value_q8 = self.capture(v, memory, info);
                if value_q8 <= 0 {
                    continue;
                }
                let opposition = if info.peak + 30 < own {
                    army(v, memory, id, target.plot, 3, 0)
                } else {
                    0
                };
                let replacement = search.as_ref().map(|origin| {
                    let plot = origin.force.proposal.plot;
                    Rally {
                        plot,
                        same_area: origin.area.contains(target.plot.index()),
                        same_region: origin.regions.get(plot.index())
                            == origin.regions.get(target.plot.index()),
                    }
                });
                for &Rally {
                    plot: rally,
                    same_area,
                    same_region,
                } in replacement
                    .as_ref()
                    .map_or(info.rallies.as_slice(), std::slice::from_ref)
                {
                    let dist = v.distance(rally, target.plot);
                    if dist == 0 {
                        continue;
                    }
                    let combat = backup
                        .map(|f| f.last_power)
                        .filter(|&n| n >= 0)
                        .unwrap_or_else(|| army(v, memory, v.actor(), rally, 10, 0));
                    let chance = odds(own, info.peak, combat, opposition, dist);
                    // Default_List order. Siege permits unwalled targets too.
                    for (slot, (operation, minimum, threshold, wartime, siege)) in
                        best.iter_mut().zip([
                            (Early, 5, 0.5, false, false),
                            (Wartime, 3, 0.25, true, false),
                            (Siege, 10, 0.6, false, true),
                            (WartimeSiege, 6, 0.4, true, true),
                        ])
                    {
                        if backup.is_some_and(|f| f.proposal.operation != operation)
                            || v.player().units.len() < minimum
                            || chance <= threshold
                            || (!siege && siege_only)
                            || (!same_area && !wartime)
                            || (same_area && !same_region && dist > if wartime { 45 } else { 30 })
                        {
                            continue;
                        }
                        let proposal = AssaultProposal {
                            enemy: id,
                            target: target.key.city,
                            generation: target.generation,
                            plot: target.plot,
                            rally,
                            operation,
                            value_q8,
                            odds_bits: chance.to_bits(),
                        };
                        // Within one evaluator, later equal expected values win.
                        if slot.is_none_or(|prior| proposal.expected() >= prior.expected()) {
                            *slot = Some(proposal);
                        }
                    }
                }
            }
            // Military::UpdateOps compares equal-priority self-starters by
            // unrounded odds and keeps the first tie.
            for proposal in best.into_iter().flatten() {
                if winner.is_none_or(|prior| proposal.odds() > prior.odds()) {
                    winner = Some(proposal);
                }
            }
        }
        winner
    }
}
