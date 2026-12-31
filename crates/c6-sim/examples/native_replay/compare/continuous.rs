//! Stop at the first disagreement. Later inputs never overwrite simulated state.
use super::*;
use crate::{opening, rows};
use c6_core::{CityId, CivicKind, GovernmentKind};
use c6_sim::runtime::{Actions, Controller, Signal};
use c6_sim::state::{
    GameState, Phase,
    diplomacy::{DiplomaticMission, Representation},
    works::{Slot, Venue, WorkIdentity},
};
use c6_sim::{
    CityOrder, Command, DiplomacyOrder, MovementOrder,
    state::{FocusDirective, FocusYield, ProductionItem, QueuePlacement},
};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Mutex},
};

// The runner and synchronous calls take turns reading the same stream.
// Observations encountered inside a call are checked when control returns.
struct Tape {
    source: Box<dyn Iterator<Item = Result<Value>> + Send>,
    observations: VecDeque<Value>,
    error: Option<String>,
}
struct Recorded(Mutex<Tape>);

impl std::fmt::Debug for Recorded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Recorded")
    }
}

impl Recorded {
    fn next(&self) -> Result<Option<Value>> {
        let mut t = self.0.lock().unwrap();
        if let Some(e) = t.error.take() {
            return Err(e.into());
        }
        if let Some(row) = t.observations.pop_front() {
            return Ok(Some(row));
        }
        t.source.next().transpose()
    }

    fn input(&self) -> Result<Value> {
        let mut t = self.0.lock().unwrap();
        if let Some(e) = &t.error {
            return Err(e.clone().into());
        }
        loop {
            let row = t.source.next().ok_or("missing controller input")??;
            match row["kind"].as_str() {
                Some("phase") if row["name"] == "controller" && row["owner"] == 63 => (),
                Some("effect" | "grant" | "selection" | "unlock" | "work_created") => (),
                Some("draw") if row["source"] == "gameplay" => (),
                _ => return Ok(row),
            }
            t.observations.push_back(row);
        }
    }

    fn respond(&self, actor: PlayerId, signal: Signal, actions: &mut Actions<'_>) -> Result<()> {
        let begin = self.input()?;
        let matches = match signal {
            Signal::CivicCompleted(kind) => {
                begin["kind"] == "review"
                    && !begin["civic"].is_null()
                    && civic(actions.state(), &begin["civic"])? == kind
            }
            Signal::GovernmentSlotsChanged => begin["kind"] == "review" && begin["civic"].is_null(),
            Signal::TechnologyAdded(kind) => {
                begin["name"] == "tech_added"
                    && key(begin["key"].as_str().ok_or("missing tech")?)
                        .eq_ignore_ascii_case(&actions.state().rules().tech(kind).key)
            }
            Signal::ReligionCreated => begin["name"] == "religion_created",
            Signal::BeliefEarned => begin["name"] == "belief_earned",
        };
        if !matches || seat(number(&begin, "owner")?) != actor {
            return Err(format!(
                "unexpected {signal:?} for {actor:?} at event {} ({})",
                begin["event_index"], begin["name"]
            )
            .into());
        }
        let scope = number(&begin, "scope")?;
        loop {
            let row = self.input()?;
            if row["scope"] != scope {
                return Err(format!(
                    "expected reaction {scope} at {} ({})",
                    row["event_index"], row["name"]
                )
                .into());
            }
            if row["kind"] == "draw" && row["source"] == "controller" {
                let cursor = actions.state().rng().gameplay;
                if actor == seat(63) && row["purpose"] == "BT Research Choice" {
                    if cursor.call_count() != number(&row, "draw")? + 1 {
                        return Err("missing automatic research roll".into());
                    }
                    continue;
                }
                if row["seed"] != cursor.seed() || row["draw"] != cursor.call_count() {
                    return Err(format!("wrong controller draw at {cursor:?}").into());
                }
                actions.draw(number(&row, "bound")?);
                continue;
            }
            if seat(number(&row, "owner")?) != actor {
                return Err("wrong reaction actor".into());
            }
            if row["kind"] == "reaction_end" {
                return Ok(());
            }
            let s = actions.state();
            let cmd = match signal {
                Signal::TechnologyAdded(_) => {
                    let cmd = orders::research(s, &row).ok_or("missing technology choice")?;
                    if actor == seat(63) {
                        let Command::Progression(c6_sim::ProgressionOrder::ChooseTech { tech }) =
                            cmd
                        else {
                            return Err("expected technology".into());
                        };
                        if s.players().get(actor).unwrap().current_tech != Some(tech) {
                            return Err(format!("expected automatic research {tech:?}").into());
                        }
                        continue;
                    }
                    cmd
                }
                Signal::ReligionCreated if row["name"] == "found_religion" => {
                    let choice = number(&row, "choice")? as usize;
                    let kind = c6_rules::ReligionKind::ALL
                        .into_iter()
                        .find(|k| k.definition_index() == choice)
                        .ok_or("unknown religion")?;
                    Command::Religion(c6_sim::ReligionOrder::DefineReligion {
                        kind,
                        custom_name: None,
                    })
                }
                Signal::BeliefEarned if row["name"] == "add_belief" => {
                    Command::Religion(c6_sim::ReligionOrder::AddBelief {
                        belief: orders::belief(s, &row["key"]).ok_or("unknown belief")?,
                    })
                }
                Signal::CivicCompleted(_) | Signal::GovernmentSlotsChanged => {
                    policy_command(s, actor, &row)?
                }
                _ => return Err(format!("unexpected input {row}").into()),
            };
            actions
                .issue(cmd)
                .map_err(|e| format!("event {} {}: {e:?}", row["event_index"], row["name"]))?;
        }
    }
}
impl Recorded {
    fn checked<T>(&self, result: Result<T>) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                self.0
                    .lock()
                    .unwrap()
                    .error
                    .get_or_insert_with(|| e.to_string());
                None
            }
        }
    }
}
impl Controller for Recorded {
    fn captured_city(
        &self,
        s: &GameState,
        actor: PlayerId,
        city: CityId,
    ) -> Option<c6_sim::CaptureDisposition> {
        self.checked(self.input().and_then(|row| {
            if row["type_key"] == "CITYCOMMAND_DESTROY"
                && seat(number(&row, "owner")?) == actor
                && let Some(Command::City(CityOrder::ResolveCapture { disposition, .. })) =
                    orders::city(s, actor, city, &row)
            {
                return Ok(disposition);
            }
            Err(format!("expected disposition of {city:?}, got {row}").into())
        }))
    }
    fn diplomatic_proposal(
        &self,
        _: &GameState,
        host: PlayerId,
        sender: PlayerId,
        _: DiplomaticMission,
    ) -> Option<bool> {
        self.checked(self.input().and_then(|row| {
            if row["name"] == "mission_reply"
                && seat(number(&row, "owner")?) == host
                && seat(number(&row, "target")?) == sender
            {
                match number(&row, "answer")? {
                    1 => return Ok(true),
                    2 => return Ok(false),
                    _ => (),
                }
            }
            Err(format!("expected mission response from {host:?}, got {row}").into())
        }))
    }
    fn react(&self, actor: PlayerId, signal: Signal, actions: &mut Actions<'_>) {
        self.checked(self.respond(actor, signal, actions));
    }
}

fn policy_command(s: &GameState, actor: PlayerId, a: &Value) -> Result<Command> {
    use c6_sim::{ProgressionOrder::*, ResearchMode, ResearchSelection};
    Ok(Command::Progression(match a["name"].as_str() {
        Some("government") => SetGovernment {
            government: GovernmentKind::new(number(a, "choice")?.try_into()?),
        },
        Some("slot_policy") => EditPolicySlots {
            clear: vec![],
            add: vec![placement(s, actor, a)?],
        },
        Some("next_civic") => QueueCivic {
            selection: ResearchSelection::Single(civic(s, &a["key"])?),
            mode: ResearchMode::Append,
        },
        _ => return Err(format!("unexpected policy input {a}").into()),
    }))
}

fn placement(s: &GameState, actor: PlayerId, a: &Value) -> Result<c6_sim::state::PolicyPlacement> {
    let p = s.players().get(actor).ok_or("policy owner")?;
    let positions = c6_sim::progression::government::policy_positions(s, p);
    let position = *positions
        .get(number(a, "arg")? as usize)
        .ok_or("missing card slot")?;
    let policy = crate::government::card(s.rules(), a["key"].as_str().ok_or("missing policy")?)?;
    Ok(c6_sim::state::PolicyPlacement { policy, position })
}

fn civic(s: &GameState, name: &Value) -> Result<CivicKind> {
    let name = key(name.as_str().ok_or("missing civic key")?);
    Ok(s.rules()
        .civics
        .iter()
        .find(|d| d.key.eq_ignore_ascii_case(name))
        .ok_or("unknown civic")?
        .kind)
}

#[path = "spies.rs"]
mod spies;

enum Subject {
    Unit(UnitId),
    Spy(spies::Call),
}

struct Run {
    spies: HashMap<(PlayerId, u32), u16>,
    sim: Simulator,
    units: Units,
    cities: HashMap<(PlayerId, u32), CityId>,
    works: HashMap<u32, WorkIdentity>,
    deferred: HashMap<UnitId, (i64, String)>,
    controller: Arc<Recorded>,
    unstarted: Option<String>,
    pending: Option<(u64, Subject)>,
}

fn number(row: &Value, field: &str) -> Result<u32> {
    Ok(row[field]
        .as_u64()
        .ok_or_else(|| format!("missing {field}"))?
        .try_into()?)
}

impl Run {
    fn sample(&mut self, b: &Value, kind: &str) -> Result<UnitId> {
        let actor = seat(number(b, "owner")?);
        let local = number(b, "id")?;
        let row: Sample = serde_json::from_value(b.clone())?;
        let s = self.sim.state();
        let id = match self.units.get(&(actor, local)) {
            Some(&id) => id,
            None => {
                let mut matches = s.units().iter().filter(|(id, u)| {
                    u.owner == actor
                        && u.plot == crate::plot(b)
                        && s.rules().unit(u.kind).key.eq_ignore_ascii_case(key(kind))
                        && !self.units.values().any(|bound| bound == id)
                });
                let (id, _) = matches.next().ok_or_else(|| {
                    format!(
                        "no {kind} for {actor:?}/{local} at {}, unbound {:?}",
                        crate::plot(b).index(),
                        s.units()
                            .iter()
                            .filter(
                                |(id, u)| u.owner == actor && !self.units.values().any(|x| x == id)
                            )
                            .map(|(_, u)| (&s.rules().unit(u.kind).key, u.plot.index()))
                            .collect::<Vec<_>>()
                    )
                })?;
                if matches.next().is_some() {
                    return Err("ambiguous unit".into());
                }
                self.units.insert((actor, local), id);
                id
            }
        };
        self.check(id, &row)?;
        Ok(id)
    }

    fn check(&self, id: UnitId, row: &Sample) -> Result<()> {
        let got = actual(self.sim.state().units().get(id));
        let want = expected(row);
        let n = if want[0] < 0 { 1 } else { FIELDS.len() };
        for i in 0..n {
            if got[i] != want[i] {
                return Err(format!(
                    "unit {}/{} {} expected {}, got {}",
                    row.owner, row.id, FIELDS[i], want[i], got[i]
                )
                .into());
            }
        }
        Ok(())
    }

    fn cursor(&self, a: &Value) -> Result<()> {
        let cursor = self.sim.state().rng().gameplay;
        if let Some(expected) = a["calls"].as_u64()
            && u64::from(cursor.call_count()) != expected
        {
            return Err(format!("expected {expected} draws, got {}", cursor.call_count()).into());
        }
        Ok(())
    }

    fn issue(&mut self, p: PlayerId, c: Command) -> Result<()> {
        self.sim.step(p, c).map_err(|e| {
            format!("{e:?} for {p:?}, obligations {:?}", self.sim.obligations(p)).into()
        })
    }
    fn end(&mut self, actor: PlayerId) -> Result<()> {
        // The native AI can leave production empty after clearing a queue.
        let pending = self.sim.obligations(actor);
        let end = if !pending.is_empty()
            && pending
                .iter()
                .all(|o| matches!(o, c6_sim::Obligation::ChooseProduction(_)))
        {
            Command::ForceEndTurn
        } else {
            Command::EndTurn
        };
        self.issue(actor, end)
    }

    fn boundary(&mut self, a: &Value) -> Result<()> {
        if a["terminal"] != true
            && let Some(id) = a["selected"].as_u64()
            && (self.sim.state().phase() != Phase::Starting
                || self.sim.state().active_player() != seat(id as u32))
        {
            return Err("wrong player handoff".into());
        }
        let rng = self.sim.state().rng().gameplay;
        let cursor = json!([rng.seed(), rng.call_count()]);
        if a["random"] != cursor {
            return Err(format!("RNG expected {}, got {cursor}", a["random"]).into());
        }
        let units = a["units"].as_array().ok_or("no units")?;
        self.spies.retain(|&(p, local), _| {
            units.iter().any(|u| {
                u["unit_key"] == "UNIT_SPY"
                    && u["id"] == local
                    && u["owner"].as_u64().is_some_and(|raw| seat(raw as u32) == p)
            })
        });
        let mut dead = 0;
        let mut off_map = 0;
        for u in units {
            // Windows keeps delayed deaths in the serialized roster until cleanup.
            if u["x"] == -9999 && u["y"] == -9999 && u["damage"] == 100 {
                let handle = (seat(number(u, "owner")?), number(u, "id")?);
                if self
                    .units
                    .get(&handle)
                    .is_some_and(|&id| self.sim.state().units().get(id).is_some())
                {
                    return Err(format!("expected death of {handle:?}").into());
                }
                dead += 1;
                continue;
            }
            if u["unit_key"] == "UNIT_SPY" {
                self.bind_spy(u)?;
                off_map += usize::from(u["x"] == -9999);
            } else {
                self.sample(u, u["unit_key"].as_str().ok_or("unit key")?)?;
            }
        }
        let s = self.sim.state();
        for (slot, queue) in a["civic_queues"]
            .as_array()
            .ok_or("missing civic queues")?
            .iter()
            .enumerate()
        {
            let actor = seat(if slot >= 15 {
                slot as u32 + 47
            } else {
                slot as u32
            });
            let native: Vec<_> = queue
                .as_array()
                .ok_or("invalid queue")?
                .iter()
                .map(|entry| civic(s, entry))
                .collect::<Result<_>>()?;
            let actual: Vec<_> = s
                .players()
                .get(actor)
                .ok_or("invalid seat")?
                .civic_queue()
                .collect();
            if actual != native {
                return Err(format!(
                    "civic queue for {actor:?} expected {native:?} got {actual:?}"
                )
                .into());
            }
        }
        let on_map = s
            .players()
            .iter()
            .flat_map(|(_, p)| p.espionage.spies.iter().flatten())
            .filter(|spy| spy.on_map())
            .count();
        // A save may still contain a departing spy's off-map unit.
        let n = s.units().iter().count() + on_map + off_map;
        if a["unit_count"] != n + dead || units.len() != n + dead {
            return Err(format!("expected {} units, got {n}", a["unit_count"]).into());
        }
        let cities = a["cities"].as_array().ok_or("no cities")?;
        for row in cities {
            let (x, y, raw, pop, native): (u32, u32, u32, u16, u32) =
                serde_json::from_value(row.clone())?;
            let pos = coordinate(x, y)?;
            let (id, c) = s
                .cities()
                .iter()
                .find(|(_, c)| c.plot == pos)
                .ok_or_else(|| format!("missing city {row}"))?;
            if c.owner != seat(raw)
                || c.population != pop
                || self
                    .cities
                    .insert((seat(raw), native), id)
                    .is_some_and(|old| old != id)
            {
                return Err(format!(
                    "city {row} has owner {:?} population {}",
                    c.owner, c.population
                )
                .into());
            }
        }
        if cities.len() != s.cities().iter().count() {
            return Err("city count".into());
        }
        Ok(())
    }
    fn extra(&self, f: &Frame) -> Result<()> {
        let s = self.sim.state();
        for sample in &f.units {
            if sample.x == -9999 && sample.y == -9999 && sample.damage == 100 {
                continue;
            }
            let Some(&(xp, level, stored, _, _, ref earned)) = sample.experience.as_ref() else {
                return Err("missing experience record".into());
            };
            let handle = (seat(sample.owner), sample.id);
            let promotions = if sample.unit_key == "UNIT_SPY" {
                let slot = *self.spies.get(&handle).ok_or("unbound spy")?;
                let agent = self.agent(handle.0, slot).ok_or("lost spy")?;
                if agent.rank != level {
                    return Err(format!(
                        "spy {handle:?} expected level {level}, got {}",
                        agent.rank
                    )
                    .into());
                }
                agent.promotions
            } else {
                let id = *self.units.get(&handle).ok_or("unbound unit")?;
                let u = s.units().get(id).ok_or("unit missing at checkpoint")?;
                let got = (u.xp, u.level, s.unit_grants(id).stored_promotions);
                if got != (xp, level, stored) {
                    return Err(format!(
                        "unit {handle:?} (XP,level,stored) expected {:?}, got {got:?}",
                        (xp, level, stored)
                    )
                    .into());
                }
                u.promotions
            };
            let mut actual: Vec<_> = promotions
                .iter_ones()
                .map(|i| s.rules().promotions[i].key.clone())
                .collect();
            let mut want: Vec<_> = earned.iter().map(|k| key(k).to_ascii_lowercase()).collect();
            actual.sort();
            want.sort();
            if actual != want {
                return Err(format!(
                    "unit {}/{} promotions expected {want:?}, got {actual:?}",
                    sample.owner, sample.id
                )
                .into());
            }
        }
        let mut balances = BTreeMap::new();
        for (raw, city, item, q8) in f
            .production
            .as_deref()
            .ok_or("missing production inventory")?
        {
            balances.insert(
                (*raw, *city, key(item).to_ascii_lowercase()),
                i64::from(*q8) * 25,
            );
        }
        for &(_, _, raw, _, native, ..) in &f.cities {
            let id = self.cities[&(seat(raw), native)];
            let c = s.cities().get(id).ok_or("lost city")?;
            use ProductionItem::*;
            let r = s.rules();
            for order in c
                .queue
                .iter()
                .chain(&c.suspended)
                .filter(|o| o.has_balance())
            {
                let item = match order.item {
                    Unit(k) | Formation { kind: k, .. } => &r.unit(k).key,
                    Building(k) | RepairBuilding(k) => &r.building(k).key,
                    Wonder { kind, .. } => &r.wonder(kind).key,
                    Project(k) => &r.project(k).key,
                    District { kind, .. } => &r.district(kind).key,
                    RepairDistrict(d) => {
                        &r.district(s.districts().get(d).ok_or("lost district")?.kind)
                            .key
                    }
                };
                let expected = balances
                    .remove(&(raw, native, item.clone()))
                    .unwrap_or_default();
                let got = i64::from(order.progress) * 64 + i64::from(order.fraction);
                if expected != got {
                    return Err(format!(
                        "production {raw}/{native} {item} expected {expected}/6400 got {got}/6400"
                    )
                    .into());
                }
            }
            let (_, _, favor, avoid) = f
                .focus
                .iter()
                .find(|r| r.0 == raw && r.1 == native)
                .copied()
                .unwrap_or_default();
            for y in [
                FocusYield::Food,
                FocusYield::Production,
                FocusYield::Gold,
                FocusYield::Science,
                FocusYield::Culture,
                FocusYield::Faith,
            ] {
                for (directive, mask) in [
                    (FocusDirective::Favor(y), favor),
                    (FocusDirective::Disfavor(y), avoid),
                ] {
                    if c.citizen_focus.contains(directive) != (mask & (1 << y as u8) != 0) {
                        return Err(format!("city {raw}/{native} {directive:?}").into());
                    }
                }
            }
        }
        if !balances.is_empty() {
            return Err(format!("missing production {balances:?}").into());
        }
        Ok(())
    }
    // These NPC decisions have no unit request in the Windows stream.
    // Use only the living scouts, sightings and troops in this simulation.
    fn raids(&mut self) -> Result<()> {
        use c6_sim::RaidOrder::*;
        let actor = seat(63);
        for i in 0..self.sim.state().tribes().len() {
            let t = &self.sim.state().tribes()[i];
            if !t.alive {
                continue;
            }
            let tribe = c6_core::TribeId::new(i as u32);
            if t.report.is_some() {
                let cmd = Command::Raid(DeliverScoutReport { scout: t.scout });
                if self.sim.validate(actor, &cmd).is_ok() {
                    self.issue(actor, cmd)?;
                }
            }
            let s = self.sim.state();
            if s.tribes()[i].raid_target(s.turn()).is_some() {
                let recruits = c6_sim::world::raid_bids(s, actor, tribe);
                self.issue(actor, Command::Raid(MusterRaid { tribe, recruits }))?;
            }
        }
        Ok(())
    }
    fn draw(&mut self, a: &Value) -> Result<()> {
        let seed = number(a, "seed")?;
        let count = number(a, "draw")?;
        let bound = number(a, "bound")? as usize;
        let cursor = self.sim.state().rng().gameplay;
        // Gameplay rolls belong to the enclosing command. The controller
        // owns only its own tie breaks, never a roll nested in game logic.
        if a["source"] == "controller" {
            if (cursor.seed(), cursor.call_count()) != (seed, count) {
                return Err(format!("controller draw {seed}/{count} at {cursor:?}").into());
            }
            self.sim.world_mut().draw_gameplay(bound as u32);
        } else if a["source"] != "gameplay" {
            return Err("unknown draw source".into());
        } else if cursor.call_count() <= count {
            return Err(format!("missing gameplay draw {} at {count}", a["purpose"]).into());
        }
        Ok(())
    }

    fn venue(&self, index: u32) -> Result<Venue> {
        let r = self.sim.rules();
        r.buildings
            .iter()
            .find(|b| u32::from(b.collection_index) == index)
            .map(|b| Venue::Building(b.kind))
            .or_else(|| {
                r.wonders
                    .iter()
                    .find(|w| u32::from(w.collection_index) == index)
                    .map(|w| Venue::Wonder(w.kind))
            })
            .ok_or_else(|| format!("unknown Great Work venue {index}").into())
    }

    // Bind the native handle to a work independently created by the sim.
    // Its identity survives swaps, theft and the loss of its original city.
    fn bind_work(&mut self, a: &Value) -> Result<()> {
        let plot = coordinate(number(a, "x")?, number(a, "y")?)?;
        let (_, city) = self
            .sim
            .state()
            .city_at_plot(plot)
            .ok_or("missing Great Work city")?;
        let venue = self.venue(number(a, "building")?)?;
        let owner = seat(number(a, "owner")?);
        let creator = number(a, "creator")?;
        let id = number(a, "work")?;
        let mut candidates = city
            .works
            .iter()
            .filter(|w| w.slot.venue == venue)
            .filter(|w| {
                creator == u32::MAX || self.units.get(&(owner, creator)) == Some(&w.creator)
            })
            .filter_map(|w| w.identity())
            .filter(|identity| !self.works.values().any(|v| v == identity));
        let identity = candidates
            .next()
            .ok_or_else(|| format!("missing new Great Work {id} at {plot:?} {venue:?}"))?;
        if candidates.next().is_some() || self.works.contains_key(&id) {
            return Err(format!("ambiguous Great Work {id}").into());
        }
        self.works.insert(id, identity);
        Ok(())
    }

    fn move_work(&mut self, actor: PlayerId, a: &Value) -> Result<()> {
        let f = &a["fields"];
        if f["0483191c"] != a["owner"] {
            return Err("unexpected Great Work owner".into());
        }
        let city = |field| -> Result<CityId> {
            self.cities
                .get(&(actor, number(f, field)?))
                .copied()
                .ok_or_else(|| "unknown Great Work city".into())
        };
        let src = city("262cb79e")?;
        let venue = self.venue(number(f, "84dbad68")?)?;
        let identity = *self
            .works
            .get(&number(f, "dc6e26b0")?)
            .ok_or("unbound Great Work")?;
        let from = self
            .sim
            .state()
            .cities()
            .get(src)
            .ok_or("lost Great Work city")?
            .works
            .iter()
            .find(|w| w.slot.venue == venue && w.identity() == Some(identity))
            .ok_or("work absent from source")?
            .slot;
        let to = Slot {
            city: city("e5f2cf9b")?,
            venue: self.venue(number(f, "b18e6fa8")?)?,
            index: number(f, "2baddf94")?.try_into()?,
        };
        self.issue(
            actor,
            Command::GreatWork(c6_sim::progression::works::Order::Move { from, to }),
        )
    }

    fn step(&mut self, a: &Value) -> Result<()> {
        if a["kind"] == "work_created" {
            return self.bind_work(a);
        }
        if a["kind"] == "draw" {
            return self.draw(a);
        }
        if a["kind"] == "frame" {
            return self.boundary(a);
        }
        if a["kind"] == "phase" {
            let actor = seat(number(a, "owner")?);
            let name = a["name"].as_str().ok_or("missing phase")?;
            if name == "closed" {
                return Ok(());
            }
            if self.sim.state().active_player() != actor || a["turn"] != self.sim.state().turn() {
                return Err(format!(
                    "expected {actor:?} on {}, got {:?} on {}",
                    a["turn"],
                    self.sim.state().active_player(),
                    self.sim.state().turn()
                )
                .into());
            }
            if actor == seat(63) && matches!(name, "controller" | "deactivate") {
                self.raids()?
            }
            return match name {
                "selected" if self.sim.state().phase() == Phase::Starting || a["step"] == 0 => {
                    Ok(())
                }
                "activate" if a["step"] == 0 => Ok(()),
                "activate" => self
                    .sim
                    .activate_selected()
                    .map_err(|e| format!("{e:?}").into()),
                "controller" | "ready" => Ok(()),
                "deactivate" => self.end(actor),
                _ => Err(format!("unexpected phase {name}").into()),
            };
        }
        if a.get("scope").is_some() {
            return Err(format!("unconsumed controller input {a}").into());
        }
        if let Some(kind) = crate::governors::kind(a) {
            use crate::governors::Call;
            let actor = seat(number(a, "owner")?);
            let s = self.sim.state();
            if actor != s.active_player() || a["turn"] != s.turn() {
                return Err("governor decision outside player turn".into());
            }
            let (governor, call) = crate::governors::resolve(&self.sim, &self.cities, kind, a)?;
            match call {
                Call::Issue(order) => self.issue(actor, Command::Progression(order))?,
                Call::Check(field, expected, actual) if actual != expected => {
                    return Err(
                        format!("{governor:?} {field} expected {expected}, got {actual}").into(),
                    );
                }
                Call::UnknownCity => return Err("unknown governor post".into()),
                Call::Check(..) | Call::Ignored => (),
            }
            if a["name"] == "player_operation" && !a["processed_at"].is_u64() {
                return Err("missing governor execution report".into());
            }
            return Ok(());
        }
        if a["kind"] == "effect" {
            let actor = seat(number(a, "owner")?);
            if matches!(a["name"].as_str(), Some("delegation" | "embassy")) {
                let host = seat(number(a, "choice")?);
                let mission = if a["name"] == "delegation" {
                    DiplomaticMission::Delegation
                } else {
                    DiplomaticMission::Embassy
                };
                let actual = self.sim.state().diplomacy().get(actor, host).representation;
                let present = actual == Representation::Present(mission);
                if a["flag"] != u8::from(present) {
                    return Err(format!(
                        "mission {actor:?} to {host:?} flag {}, got {actual:?}",
                        a["flag"]
                    )
                    .into());
                }
                return Ok(());
            }
            if a["name"] == "recruit_person" {
                let id = number(a, "choice")?;
                if self.sim.state().great_people().past.iter().any(|p| {
                    u32::from(p.person.0) == id
                        && p.recipient.is_some_and(|(owner, _)| owner == actor)
                }) {
                    return Ok(());
                }
                return Err(format!("missing recruitment {id} by {actor:?}").into());
            }
            // Automatic movement exhaustion already ran in the enclosing phase.
            if a["name"] != "finish_moves" {
                return Err(format!("unknown effect {}", a["name"]).into());
            }
            if a["unit_key"] == "UNIT_SPY" {
                return self.spy_call(actor, a);
            }
            let id = *self
                .units
                .get(&(actor, number(a, "unit")?))
                .ok_or("unbound automatic unit")?;
            if self
                .pending
                .replace((
                    a["event_index"].as_u64().ok_or("missing effect")?,
                    Subject::Unit(id),
                ))
                .is_some()
            {
                return Err("overlapping effects".into());
            }
            return Ok(());
        }
        if a["phase"] != "closing" && a["phase"] != "world" {
            self.cursor(a)?;
        }
        if a["kind"] == "result" {
            let (event, subject) = self.pending.take().ok_or("unexpected unit result")?;
            if a["action"] != event {
                return Err("mispaired result".into());
            }
            let id = match subject {
                Subject::Spy(call) => return self.spy_return(call, a),
                Subject::Unit(id) => id,
            };
            if a["after"].is_null() {
                if let Some(reason) = self.unstarted.take() {
                    return Err(format!("request {event} {reason}, but native removed unit").into());
                }
                return if self.sim.state().units().get(id).is_none() {
                    Ok(())
                } else {
                    Err("expected unit removal".into())
                };
            }
            if let Some(reason) = self.unstarted.take() {
                let front = self.deferred.get(&id).map(|(handler, _)| *handler);
                if !a["starts"]
                    .as_array()
                    .ok_or("missing execution trace")?
                    .is_empty()
                    || a["after"]["queue"] != usize::from(front.is_some())
                    || a["after"]["front"] != front.unwrap_or(-1)
                {
                    return Err(format!("request {event} {reason}, predicted queue {front:?}, got front {} and starts {}",a["after"]["front"],a["starts"]).into());
                }
            }
            return self.check(id, &serde_json::from_value(a["after"].clone())?);
        }
        if a["kind"] == "unlock" {
            let actor = seat(number(a, "owner")?);
            let player = self.sim.state().players().get(actor).unwrap();
            let r = self.sim.rules();
            let name = key(a["type_key"].as_str().ok_or("missing discovery")?);
            let got = if a["name"] == "civic_completed" {
                r.civics
                    .iter()
                    .any(|d| d.key.eq_ignore_ascii_case(name) && player.has_civic(d.kind))
            } else {
                r.techs
                    .iter()
                    .any(|d| d.key.eq_ignore_ascii_case(name) && player.has_tech(d.kind))
            };
            return if got {
                Ok(())
            } else {
                Err(format!("missing discovery {name}").into())
            };
        }
        if !matches!(
            a["kind"].as_str(),
            Some("action" | "selection" | "input" | "clear")
        ) {
            return Err(format!("unhandled {}", a["kind"]).into());
        }
        let actor = seat(number(a, "owner")?);
        let s = self.sim.state();
        let name = a["name"].as_str().ok_or("no name")?;
        let player = s.players().get(actor).ok_or("missing player")?;
        if actor != s.active_player() || a["turn"] != s.turn() {
            return Err(format!(
                "expected {:?} on {}, got {:?} on {}",
                actor,
                a["turn"],
                s.active_player(),
                s.turn()
            )
            .into());
        }
        // Progress notifications must never select or replace research.
        if a["kind"] == "selection" {
            let civic = civic(s, &a["key"])?;
            return if player.current_civic == Some(civic)
                || player.civic_progress_precise(civic.index()) > 0
                || player.has_civic(civic)
            {
                Ok(())
            } else {
                Err(format!("unexpected civic progress {}", a["key"]).into())
            };
        }
        match name {
            "cancel_move" | "cancel_fortify" | "cancel_swap" | "cancel_build_improvement" => {
                let unit = *self
                    .units
                    .get(&(actor, number(a, "unit")?))
                    .ok_or("unknown cancellation")?;
                if let Some((_, operation)) = self.deferred.remove(&unit) {
                    let expected = match name {
                        "cancel_move" => "UNITOPERATION_MOVE_TO",
                        "cancel_swap" => "UNITOPERATION_SWAP_UNITS",
                        "cancel_fortify" => "UNITOPERATION_FORTIFY",
                        _ => "UNITOPERATION_BUILD_IMPROVEMENT",
                    };
                    if operation != expected {
                        return Err(format!("cannot {name} with deferred {operation}").into());
                    }
                    return Ok(());
                }
                if a["phase"] == "opening" {
                    let current = s.units().get(unit).ok_or("missing unit after opening")?;
                    if current.has_pending_operation() {
                        return Err("expected opening to clear the unit operation".into());
                    }
                    return Ok(());
                }
                self.issue(actor, Command::Movement(MovementOrder::Cancel { unit }))
            }
            "player_operation" if a["type_key"] == "BRIBE_CLAN" => {
                let camp = c6_core::PlotId::new(number(&a["fields"], "0d893a64")?);
                let command = Command::Combat(c6_sim::CombatOrder::ClanDeal {
                    camp,
                    deal: c6_rules::barbarians::ClanDeal::Bribe,
                });
                let processed = a
                    .get("processed_at")
                    .ok_or("missing player operation outcome")?;
                match self.sim.step(actor, command) {
                    Ok(()) if processed.is_u64() => Ok(()),
                    Ok(()) => Err("native declined the clan bribe".into()),
                    Err(c6_sim::CommandError::Rule(reason))
                        if processed.is_null() && reason == "unavailable clan deal" =>
                    {
                        Ok(())
                    }
                    Err(e) => {
                        Err(format!("bribe at {camp:?}, processed at {processed}: {e:?}").into())
                    }
                }
            }
            "player_operation" => {
                if !a["processed_at"].is_u64() {
                    return Err("missing player operation execution".into());
                }
                if a["type_key"] == "SET_ESCAPE_ROUTE" {
                    let native = number(&a["fields"], "c26f6f5b")?;
                    let spy = *self
                        .spies
                        .get(&(actor, native))
                        .ok_or("unknown escaping spy")?;
                    let order = orders::spy(&self.sim, spy, a).ok_or("unknown escape route")?;
                    return self.issue(actor, order);
                }
                if a["type_key"] == "MOVE_GREAT_WORK" {
                    return self.move_work(actor, a);
                }
                self.issue(
                    actor,
                    orders::player(a).ok_or("unsupported player operation")?,
                )
            }
            "found_pantheon" => {
                let belief = orders::belief(self.sim.state(), &a["key"]).ok_or("unknown belief")?;
                self.issue(
                    actor,
                    Command::Religion(c6_sim::ReligionOrder::FoundPantheon { belief }),
                )
            }
            "city_command"
                if matches!(
                    a["type_key"].as_str(),
                    Some("CITYCOMMAND_DESTROY" | "CITYCOMMAND_RANGE_ATTACK")
                ) =>
            {
                let local = number(a, "city")?;
                let city = if a["type_key"] == "CITYCOMMAND_DESTROY" {
                    // A captured city receives a new local ID before its first save.
                    let city = s.pending_capture().ok_or("no pending capture")?.city;
                    if self
                        .cities
                        .insert((actor, local), city)
                        .is_some_and(|old| old != city)
                    {
                        return Err("conflicting capture handle".into());
                    }
                    city
                } else {
                    *self
                        .cities
                        .get(&(actor, local))
                        .ok_or("unknown attacking city")?
                };
                self.issue(
                    actor,
                    orders::city(self.sim.state(), actor, city, a)
                        .ok_or("invalid city command or target")?,
                )
            }
            "city_command"
                if a["type_key"] == "CITYCOMMAND_PURCHASE"
                    && a["parameters"]["purchase_mode"] == 4 =>
            {
                let city = *self
                    .cities
                    .get(&(actor, number(a, "city")?))
                    .ok_or("unknown purchasing city")?;
                let plot = coordinate(
                    number(&a["parameters"], "x")?,
                    number(&a["parameters"], "y")?,
                )?;
                self.issue(actor, Command::City(CityOrder::PurchasePlot { city, plot }))
            }
            "city_command" if a["type_key"] == "CITYCOMMAND_SET_FOCUS" => {
                let city = *self
                    .cities
                    .get(&(actor, number(a, "city")?))
                    .ok_or("unknown focus city")?;
                // SetFocus v1, zero modifiers, directive Favor, yield Food.
                let enabled = match a["parameters"]["wire"].as_str() {
                    Some("0100000000000000000000000000000001") => true,
                    Some("0100000000000000000000000000000000") => false,
                    _ => return Err("unknown focus parameters".into()),
                };
                self.issue(
                    actor,
                    Command::City(CityOrder::SetCitizenFocus {
                        city,
                        directive: FocusDirective::Favor(FocusYield::Food),
                        enabled,
                    }),
                )
            }
            "offer_delegation" | "offer_embassy" => self.issue(
                actor,
                Command::Diplomacy(DiplomacyOrder::OfferMission {
                    target: seat(number(a, "target")?),
                    mission: if name == "offer_delegation" {
                        DiplomaticMission::Delegation
                    } else {
                        DiplomaticMission::Embassy
                    },
                }),
            ),
            "envoy" => self.issue(
                actor,
                Command::Diplomacy(DiplomacyOrder::SendEnvoy {
                    city_state: seat(number(a, "choice")?),
                }),
            ),
            "slot_policy" | "government" => self.issue(actor, policy_command(s, actor, a)?),
            "production_clear" => {
                let city = *self
                    .cities
                    .get(&(actor, number(a, "city")?))
                    .ok_or("unknown city")?;
                for index in (0..s.cities().get(city).ok_or("lost city")?.queue.len()).rev() {
                    self.issue(
                        actor,
                        Command::City(CityOrder::CancelProduction { city, index }),
                    )?;
                }
                Ok(())
            }
            "civic" | "next_civic" | "research" => self.issue(
                actor,
                orders::research(self.sim.state(), a).ok_or("unknown research")?,
            ),
            "unit_operation" | "unit_command" | "finish_moves" => {
                if a["unit_key"] == "UNIT_SPY" {
                    return self.spy_call(actor, a);
                }
                if self.pending.is_some() {
                    return Err("unfinished request".into());
                }
                let id = self.sample(
                    &a["before"],
                    a["unit_key"].as_str().ok_or("missing unit type")?,
                )?;
                self.pending = Some((a["event_index"].as_u64().unwrap(), Subject::Unit(id)));
                if let Some((front, _)) = self.deferred.remove(&id)
                    && (a["before"]["queue"] != 1
                        || a["before"]["front"] != front
                        || a["append"] != 0)
                {
                    return Err("expected replacement of the deferred order".into());
                }
                // The naval AI can submit an invalid operation ID. No handler
                // runs. Require an empty queue and verify the independent return.
                if name == "unit_operation"
                    && a["handler"] == -1
                    && a["hash"] == "00000000"
                    && a["parameters"].is_null()
                    && a["before"]["queue"] == 0
                {
                    self.unstarted = Some("invalid native handler".into());
                    return Ok(());
                }
                // A newly trained escort partner may have no earlier sample.
                // Formation requires co-location. Bind only a unique new unit.
                if a["type_key"] == "UNITCOMMAND_ENTER_FORMATION" {
                    let partner = number(&a["parameters"], "target_id")?;
                    if !self.units.contains_key(&(actor, partner)) {
                        let s = self.sim.state();
                        let plot = s.units().get(id).unwrap().plot;
                        let mut new = s.units().iter().filter(|(k, u)| {
                            u.owner == actor
                                && u.plot == plot
                                && !self.units.values().any(|v| v == k)
                        });
                        let (found, _) = new.next().ok_or("missing formation partner")?;
                        if new.next().is_some() {
                            return Err("ambiguous formation partner".into());
                        }
                        self.units.insert((actor, partner), found);
                    }
                }
                let order = orders::unit(&self.sim, &self.units, id, a);
                // Manager::Add clears before testing the replacement. Even
                // an unstarted MakeTradeRoute spends movement in Deactivate.
                if a["type_key"] == "UNITOPERATION_MAKE_TRADE_ROUTE"
                    && a["append"] == 0
                    && a["before"]["queue"] == 1
                    && a["before"]["front"] == a["handler"]
                    && !self.sim.state().units().get(id).unwrap().movement.is_zero()
                {
                    self.issue(
                        actor,
                        Command::Movement(MovementOrder::FinishMoves { unit: id }),
                    )?;
                }
                let s = self.sim.state();
                let u = s.units().get(id).unwrap();
                let moved = u.movement < c6_sim::movement::individual_movement(s, u);
                let pending = u.has_pending_operation();
                // Manager::Add queues a replacement before checking CanStart.
                // Operations that need movement cannot run on a spent unit.
                let blocked = u.movement.is_zero()
                    && matches!(
                        a["type_key"].as_str(),
                        Some("UNITOPERATION_FOUND_CITY" | "UNITOPERATION_SWAP_UNITS")
                    );
                let reason = if a["type_key"] == "UNITOPERATION_TOURISM_BOMB"
                    && u.plot
                        != coordinate(
                            number(&a["parameters"], "x")?,
                            number(&a["parameters"], "y")?,
                        )? {
                    "band away from concert site".to_owned()
                } else if blocked {
                    "no movement".to_owned()
                } else {
                    match self.sim.step(actor, order.ok_or("unsupported unit order")?) {
                        Ok(()) => return Ok(()),
                        Err(
                            e @ (c6_sim::CommandError::Rule(_) | c6_sim::CommandError::Move(_)),
                        ) if name == "unit_operation" && a["append"] == 0 => format!("{e:?}"),
                        Err(e) => return Err(format!("{e:?}").into()),
                    }
                };
                if pending {
                    self.issue(actor, Command::Movement(MovementOrder::Cancel { unit: id }))?;
                }
                // Activate pops a fresh, unstartable order only if the unit
                // hasn't moved. Its return must independently agree on the
                // queue, lack of Start calls and all unit counters.
                if moved {
                    let kind = a["type_key"].as_str().ok_or("missing operation type")?;
                    self.deferred
                        .insert(id, (i64::from(number(a, "handler")?), kind.to_owned()));
                }
                self.unstarted = Some(reason);
                Ok(())
            }
            "city_operation" | "city_command"
                if a["type_key"] == "CITYOPERATION_BUILD"
                    || a["type_key"] == "CITYCOMMAND_PURCHASE" =>
            {
                let local = number(a, "city")?;
                let city = match self.cities.get(&(actor, local)) {
                    Some(&id) => id,
                    None => {
                        let mut new = s.cities().iter().filter(|(id, c)| {
                            c.owner == actor && !self.cities.values().any(|v| v == id)
                        });
                        let (id, _) = new.next().ok_or("missing city")?;
                        if new.next().is_some() {
                            return Err("ambiguous city".into());
                        }
                        self.cities.insert((actor, local), id);
                        id
                    }
                };
                let name = a["parameters"]["item"].as_str().ok_or("unknown build")?;
                let r = self.sim.rules();
                let item = if name.starts_with("UNIT_") {
                    ProductionItem::Unit(
                        r.units
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                            .ok_or("unit")?
                            .kind,
                    )
                } else if let Some(wonder) = r.wonders.iter().find(|w| {
                    w.key.eq_ignore_ascii_case(key(name)) && name.starts_with("BUILDING_")
                }) {
                    ProductionItem::Wonder {
                        kind: wonder.kind,
                        plot: crate::plot(&a["parameters"]),
                    }
                } else if name.starts_with("DISTRICT_") {
                    let district = r
                        .districts
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                        .ok_or("unknown district")?;
                    ProductionItem::District {
                        kind: district.kind,
                        plot: crate::plot(&a["parameters"]),
                    }
                } else {
                    ProductionItem::Building(
                        r.buildings
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                            .ok_or("building")?
                            .kind,
                    )
                };
                let order = if a["type_key"] == "CITYCOMMAND_PURCHASE" {
                    use c6_sim::economy::Currency;
                    if a["parameters"]["formation"].as_u64().unwrap_or_default() != 0 {
                        return Err("unsupported purchase formation".into());
                    }
                    let currency = match number(&a["parameters"], "yield_index")? {
                        2 => Currency::Gold,
                        5 => Currency::Faith,
                        _ => return Err("unknown purchase currency".into()),
                    };
                    CityOrder::Purchase {
                        city,
                        item,
                        currency,
                    }
                } else {
                    CityOrder::Produce {
                        city,
                        item,
                        placement: QueuePlacement::Exclusive,
                    }
                };
                self.issue(actor, Command::City(order))
            }
            _ => Err("unsupported request".into()),
        }
    }
}

pub fn run(mut args: impl Iterator<Item = String>) -> Result<()> {
    let path = args.next().ok_or("--from-start RUN")?;
    let mut rows = rows::<Value>(&Path::new(&path).join("game.jsonl"))?;
    let header = rows.next().ok_or("no header")??;
    let start = rows.next().ok_or("no opening")??;
    let boundary = args
        .next()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(&path).join("boundaries.jsonl"));
    let mut saves = crate::rows::<Value>(&boundary)?;
    if saves.next().ok_or("missing boundary header")?? != header {
        return Err("wrong boundary header".into());
    }
    let mut checkpoint = |seen: &Value, run: &Run| -> Result<()> {
        let f: Frame = serde_json::from_value(saves.next().ok_or("missing boundary")??)?;
        if seen["event_index"] != f.event_index || seen["file"] != f.file {
            return Err("wrong save".into());
        }
        run.extra(&f)
    };
    let mut run = Run {
        sim: opening::load(&header, &start)?,
        units: HashMap::new(),
        cities: HashMap::new(),
        works: HashMap::new(),
        pending: None,
        spies: HashMap::new(),
        controller: Arc::new(Recorded(Mutex::new(Tape {
            source: Box::new(rows),
            observations: VecDeque::new(),
            error: None,
        }))),
        unstarted: None,
        deferred: HashMap::new(),
    };
    if header["replay_version"] != 2 {
        return Err("expected replay version 2".into());
    }
    run.sim.runtime_mut().controller = Some(run.controller.clone());
    for u in start["units"].as_array().ok_or("missing roster")? {
        run.sample(u, u["unit_key"].as_str().unwrap())?;
    }
    if run.units.len() != run.sim.state().units().iter().count() {
        return Err("opening roster mismatch".into());
    }
    let mut terminal = false;
    let mut frame_count = 1;
    checkpoint(&start, &run)?;
    let mut i = 0;
    while let Some(a) = run.controller.next()? {
        i += 1;
        let kind = a["type_key"]
            .as_str()
            .or_else(|| a["name"].as_str())
            .or_else(|| a["kind"].as_str())
            .unwrap();
        if terminal {
            if a["kind"] != "footer"
                || a["frames"] != frame_count
                || run.controller.next()?.is_some()
                || saves.next().is_some()
                || run.pending.is_some()
            {
                return Err("incomplete or inconsistent replay footer".into());
            }
            let v = run
                .sim
                .state()
                .victory()
                .ok_or("native victory absent from simulation")?;
            use c6_sim::state::VictoryKind::*;
            let condition = match v.kind {
                Domination => "conquest",
                Science => "technology",
                Culture => "culture",
                Religion => "religious",
                Diplomacy => "diplomatic",
                Score => "score",
                LastStanding => "default",
            };
            if a["condition"] != condition
                || a["turn"] != v.turn
                || seat(number(&a, "winner")?) != v.winner
            {
                return Err(format!("unexpected victory {v:?}, expected {a}").into());
            }
            println!(
                "seed {} matched {frame_count} frames through {v:?}",
                header["seed"]
            );
            return Ok(());
        }
        if a["kind"] == "frame" {
            terminal = a["terminal"] == true;
            frame_count += 1;
        }
        if let Err(e) = run.step(&a).and_then(|()| {
            if let Some(e) = run.controller.0.lock().unwrap().error.take() {
                return Err(e.into());
            }
            if a["kind"] == "frame" {
                checkpoint(&a, &run)
            } else {
                Ok(())
            }
        }) {
            return Err(format!(
                "seed {} after {i} rows, turn {} step {} event {} {kind}: {e}",
                header["seed"], a["turn"], a["step"], a["event_index"]
            )
            .into());
        }
    }
    Err("no terminal result".into())
}
