//! Private city-state observations and off-turn evaluation. No foreign city
//! reference or path through unexplored terrain is given to a player policy.
use super::{NpcDriver, Sighting, homeland};
use c6_core::{BitMask64, CityId, DistrictId, PlayerId, PlotId, ResourceKind};
use c6_sim::state::{GameState, PlayerKind, works::Work};
use c6_sim::{Simulator, combat, economy};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

mod evaluate;
mod force;
pub use evaluate::{AssaultProposal, AssaultType};
pub use force::{AssaultForce, AssaultStage};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Key {
    owner: PlayerId,
    city: CityId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Defense {
    id: DistrictId,
    plot: PlotId,
    garrison_q8: i32,
    walls: bool,
    shot: i32,
}

/// Only the Great Work scoring inputs, excluding host slot, movement
/// lock, creator unit and the archaeological site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct KnownWork {
    kind: c6_rules::WorkKind,
    author: Option<c6_rules::works::WorkId>,
    artifact: Option<(c6_rules::Era, PlayerId)>,
}

impl From<&Work> for KnownWork {
    fn from(work: &Work) -> Self {
        Self {
            kind: work.kind,
            author: work.authorship.map(|a| a.id),
            artifact: work.artifact.map(|a| (a.site.oldest(), a.origin)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Report {
    key: Key,
    generation: u32,
    plot: PlotId,
    observed: u32,
    coastal: bool,
    peak: i32,
    population: u16,
    capital: bool,
    original: bool,
    output: [i32; 6],
    wonders: BitMask64,
    works: Vec<KnownWork>,
    district_seen: Option<u32>,
    resources: Vec<ResourceKind>,
    defenses: Vec<Defense>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Connections {
    origin: CityId,
    generation: u32,
    connected: Vec<Key>,
    failed: Vec<Key>,
}

/// Discovery order matters both to the connection budget and to equal bids.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CityTargets {
    started: Option<u32>,
    turn: Option<u32>,
    reports: Vec<Report>,
    pub(super) camps: Vec<PlotId>,
    paths: Vec<Connections>,
    proposal: Option<AssaultProposal>,
}

impl NpcDriver {
    /// Drive the active NPC, including its private off-turn observations.
    /// Pass the result to Simulator::execute_decision.
    pub fn decide(&mut self, sim: &Simulator) -> c6_sim::Decision {
        let v =
            PlayerView::from_simulator(sim, sim.state().active_player()).expect("active player");
        self.observe_city_targets(sim, &v);
        self.decide_from_view(&v)
    }

    /// Targets::UpdateKnowledgeBase refreshes even fogged districts on
    /// revealed plots, information intentionally unavailable via PlayerView.
    pub(crate) fn observe_city_targets(&mut self, sim: &Simulator, v: &PlayerView<'_>) {
        let s = sim.state();
        if v.player().kind != PlayerKind::CityState {
            return;
        }
        let seat = self.state.seat_mut(v.actor());
        let targets = &mut seat.city_targets;
        targets.retire_components(s, v);
        if targets.turn == Some(s.turn()) {
            return;
        }
        targets.turn = Some(s.turn());
        // CivKnowledge retains discovery order. Revealed camp locations
        // are checked against the map even after they leave sight.
        targets.camps.retain(|&p| s.board().has_camp(p));
        for index in v.player().discovered.iter_ones() {
            let p = PlotId::new(index as u32);
            if s.board().has_camp(p) && !targets.camps.contains(&p) {
                targets.camps.push(p);
            }
        }
        targets.survey(sim, v);
        targets.connect(sim, v);
        targets.proposal = None;
        // EvaluateNewOps clears backups even if there are no valid bids.
        for op in &mut seat.operations {
            if let super::NpcOperation::Assault(f) = op {
                f.backup = None;
            }
        }
        if v.player().units.len() >= 3
            && targets
                .reports
                .iter()
                .any(|r| v.is_at_war(r.key.owner) && targets.connected(r.key))
        {
            // The tactical planner advances the persistent sightings when
            // it activates. Evaluate the same tick without advancing it twice.
            let mut army = seat.observations.clone();
            homeland::age_reports(v, &mut army);
            homeland::observe(v, &mut army);
            let candidates = targets.candidates(s, v, &seat.operations);
            let proposal = targets.evaluate(&candidates, v, &army, None);
            for op in &mut seat.operations {
                if let super::NpcOperation::Assault(f) = op
                    && candidates
                        .iter()
                        .any(|c| c.target.key.owner == f.proposal.enemy)
                {
                    let search = BackupSearch {
                        force: f,
                        area: land_area(s, f.proposal.plot),
                        regions: s.board().camp_regions(),
                    };
                    f.backup = targets.evaluate(&candidates, v, &army, Some(search));
                }
            }
            targets.proposal = proposal;
        }
    }
}

impl CityTargets {
    pub(super) fn local_resistance(
        &self,
        v: &PlayerView<'_>,
        plot: PlotId,
        memory: &[Sighting],
    ) -> i32 {
        let mut strength: i32 = memory
            .iter()
            .filter(|s| s.age <= 2 && v.is_at_war(s.owner) && v.distance(s.plot, plot) <= 3)
            .map(|s| homeland::strength(v, s))
            .sum();
        let mut defended = false;
        for city in self
            .reports
            .iter()
            .filter(|r| v.is_at_war(r.key.owner) && v.distance(r.plot, plot) <= 3)
        {
            let defense = city.defense(false);
            strength += defense;
            if !defended && defense > 0 {
                strength += city.peak;
                defended = true;
            }
        }
        strength
    }

    pub fn proposal(&self) -> Option<AssaultProposal> {
        self.proposal
    }

    fn connected(&self, key: Key) -> bool {
        self.paths.iter().any(|p| p.connected.contains(&key))
    }

    // Targets::CityDestroyed retires a city when any of its districts
    // has been revealed. In particular, a hidden center can lose its
    // component between orders. Never survey the replacement here.
    fn retire_components(&mut self, s: &GameState, v: &PlayerView<'_>) {
        self.reports.retain(|r| {
            let known_district = r.district_seen.is_some() || v.is_discovered(r.plot);
            if (!known_district
                || s.cities().get(r.key.city).is_some_and(|c| {
                    c.owner == r.key.owner
                        && c.plot == r.plot
                        && c.ownership_generation == r.generation
                }))
                && s.players().get(r.key.owner).is_some_and(|p| p.alive)
            {
                return true;
            }
            for paths in &mut self.paths {
                paths.connected.retain(|k| *k != r.key);
                paths.failed.retain(|k| *k != r.key);
            }
            if self
                .proposal
                .is_some_and(|p| p.target == r.key.city && p.enemy == r.key.owner)
            {
                self.proposal = None;
            }
            false
        });
        self.paths.retain(|p| {
            let city = v.own_city(p.origin);
            if city.is_some_and(|c| c.ownership_generation == p.generation) {
                return true;
            }
            // A bid belongs to the rally city that evaluated it. A transfer
            // and recapture can leave the same ID and plot between orders.
            if self.proposal.is_some_and(|bid| {
                s.cities()
                    .get(p.origin)
                    .is_some_and(|c| c.plot == bid.rally)
            }) {
                self.proposal = None;
            }
            false
        });
    }

    fn survey(&mut self, sim: &Simulator, v: &PlayerView<'_>) {
        let s = sim.state();
        let b = s.board();
        let rules = sim.rules();
        for index in v.player().discovered.iter_ones() {
            let plot = PlotId::new(index as u32);
            let district = b.district(plot).and_then(|id| s.districts().get(id));
            let wonder = if district.is_none() && v.is_visible(plot) {
                b.wonder(plot)
                    .or_else(|| b.wonder_site(plot).map(|w| w.kind))
            } else {
                None
            };
            let id = if let Some(d) = district {
                d.city
            } else if let (Some(_), Some(city)) = (wonder, b.city_owner(plot)) {
                city
            } else {
                continue;
            };
            let Some(c) = s.cities().get(id) else {
                continue;
            };
            if c.owner != v.actor() && !v.has_met(c.owner) {
                continue;
            }
            let key = Key {
                owner: c.owner,
                city: id,
            };
            let i = self
                .reports
                .iter()
                .position(|r| r.key == key)
                .unwrap_or_else(|| {
                    self.reports.push(Report {
                        key,
                        generation: c.ownership_generation,
                        plot: c.plot,
                        observed: s.turn(),
                        coastal: b.is_coastal_land(c.plot),
                        peak: 0,
                        population: c.population,
                        original: c.is_original_capital,
                        capital: s.players().get(c.owner).unwrap().capital == id,
                        output: economy::city_output_whole(s, id),
                        wonders: BitMask64::EMPTY,
                        works: Vec::new(),
                        district_seen: None,
                        resources: Vec::new(),
                        defenses: Vec::new(),
                    });
                    self.reports.len() - 1
                });
            let r = &mut self.reports[i];
            if v.is_at_war(c.owner) {
                r.peak = i32::from(s.players().get(c.owner).unwrap().highest_melee_strength);
            }
            if r.observed != s.turn() {
                r.observed = s.turn();
                // InitializeTeamDefs tests the coast at launch. Flooding
                // can change that condition after discovery.
                r.coastal = b.is_coastal_land(c.plot);
                r.population = c.population;
                r.capital = s.players().get(c.owner).unwrap().capital == id;
                r.original = c.is_original_capital;
                r.output = economy::city_output_whole(s, id);
            }
            if let Some(k) = wonder {
                r.wonders.insert(k.index());
                continue;
            }
            // A wonder teaches the city vector, but only observing a
            // district reveals its Great Works and improved local resources.
            if r.district_seen != Some(s.turn()) {
                r.district_seen = Some(s.turn());
                r.works.clear();
                r.works.extend(c.works.iter().map(KnownWork::from));
                r.resources.clear();
                let visibility = s.resource_visibility(c.owner).unwrap();
                for &p in &c.territory {
                    if b.city_owner(p) == Some(id)
                        && v.distance(p, c.plot) <= economy::CITY_WORK_RADIUS
                        && b.improvement(p).is_some()
                        && !b.is_improvement_pillaged(p)
                        && let Some(k) = b.resource(p)
                        && visibility.sees_resource(rules.resource(k))
                        && !r.resources.contains(&k)
                    {
                        r.resources.push(k);
                    }
                }
            }
            let d = district.unwrap();
            if let Some((garrison_q8, walls, shot)) = combat::district_ratings(s, d.id) {
                let entry = Defense {
                    id: d.id,
                    plot,
                    garrison_q8,
                    walls,
                    shot,
                };
                if let Some(old) = r.defenses.iter_mut().find(|x| x.id == d.id) {
                    *old = entry;
                } else {
                    r.defenses.push(entry);
                }
            }
        }
    }

    fn connect(&mut self, sim: &Simulator, v: &PlayerView<'_>) {
        let s = sim.state();
        let mut search = v.trade_search();
        for (origin, city) in v.cities_in_slot_order() {
            let i = self
                .paths
                .iter()
                .position(|p| p.origin == origin)
                .unwrap_or_else(|| {
                    self.paths.push(Connections {
                        origin,
                        generation: city.ownership_generation,
                        connected: Vec::new(),
                        failed: Vec::new(),
                    });
                    self.paths.len() - 1
                });
            let paths = &mut self.paths[i];
            // Reacquisition by the original owner creates another city
            // component. Never reuse a path to an earlier incarnation.
            let known = |k: &Key| self.reports.iter().any(|r| r.key == *k);
            paths.connected.retain(known);
            paths.failed.retain(known);
            // Trade::City tests all cities on an empty cache. Otherwise
            // PATH_CHECKS_PER_TURN is two. A quiet pass forgets failures.
            let cold = paths.connected.is_empty();
            let mut checks = 0;
            for r in &self.reports {
                let key = r.key;
                if key.city == origin
                    || paths.connected.contains(&key)
                    || paths.failed.contains(&key)
                    || !v.is_discovered(r.plot)
                    || !s
                        .cities()
                        .get(key.city)
                        .is_some_and(|c| c.owner == key.owner)
                {
                    continue;
                }
                if !cold {
                    checks += 1;
                    if checks > 2 {
                        break;
                    }
                }
                if search.connected(origin, key.city) {
                    paths.connected.push(key);
                } else {
                    paths.failed.push(key);
                }
            }
            if checks == 0 {
                paths.failed.clear();
            }
        }
    }
}

struct BackupSearch<'a> {
    force: &'a AssaultForce,
    area: c6_core::BitSet,
    regions: &'a [u16],
}

struct Rally {
    plot: PlotId,
    same_area: bool,
    same_region: bool,
}

struct Candidate<'a> {
    target: &'a Report,
    peak: i32,
    strength: i32,
    war_score_q8: i32,
    pressure: i32,
    rallies: Vec<Rally>,
}

fn land_area(s: &GameState, start: PlotId) -> c6_core::BitSet {
    let b = s.board();
    let mut area = c6_core::BitSet::new(b.plot_count());
    let mut stack = vec![start];
    area.insert(start.index());
    while let Some(p) = stack.pop() {
        for q in b.geometry().neighbors_raw(p) {
            if q.is_some() && b.is_passable_land(q) && area.insert(q.index()) {
                stack.push(q);
            }
        }
    }
    area
}

impl CityTargets {
    // The evaluator receives aggregate opponent stats, pressure and
    // geographic relationships only for known, connected wartime targets.
    fn candidates(
        &self,
        s: &GameState,
        v: &PlayerView<'_>,
        active: &[super::NpcOperation],
    ) -> Vec<Candidate<'_>> {
        let mut origins = Vec::new();
        let mut targets = Vec::new();
        let regions = s.board().camp_regions();
        for (id, enemy) in s.players().iter() {
            if id == v.actor() || !v.has_met(id) || !v.is_at_war(id) || !enemy.alive {
                continue;
            }
            for target in self.reports.iter().filter(|r| r.key.owner == id) {
                // XP2 advances its index but keeps the rejected city pointer until
                // this enemy's search is exhausted. No evaluator gets past it.
                if !self.connected(target.key)
                    || active.iter().any(|op| match op {
                        super::NpcOperation::Assault(f) => f.proposal.plot == target.plot,
                        super::NpcOperation::Relief { home_plot, .. } => *home_plot == target.plot,
                        super::NpcOperation::DefendHome { .. }
                        | super::NpcOperation::Garrison { .. } => false,
                        super::NpcOperation::FreeCityAssault { target_plot, .. } => {
                            *target_plot == target.plot
                        }
                    })
                {
                    break;
                }
                let Some(city) = s.cities().get(target.key.city).filter(|c| c.owner == id) else {
                    continue;
                };
                if origins.is_empty() {
                    for (_, home) in v.cities_in_slot_order() {
                        origins.push((home.plot, land_area(s, home.plot)));
                    }
                }
                if origins.is_empty() {
                    continue;
                }
                targets.push(Candidate {
                    target,
                    peak: i32::from(enemy.highest_melee_strength),
                    strength: enemy.land_military_strength,
                    war_score_q8: s.diplomacy().get(v.actor(), id).war_score_q8,
                    pressure: c6_sim::diplomacy::loyalty::captured_identity_pressure_q8(
                        s,
                        city,
                        v.actor(),
                    ),
                    rallies: origins
                        .iter()
                        .map(|(plot, area)| Rally {
                            plot: *plot,
                            same_area: area.contains(target.plot.index()),
                            same_region: regions.get(plot.index())
                                == regions.get(target.plot.index()),
                        })
                        .collect(),
                });
            }
        }
        targets
    }
}

#[cfg(test)]
mod tests;
