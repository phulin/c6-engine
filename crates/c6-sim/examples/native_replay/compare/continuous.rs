//! Stop at the first disagreement. Later inputs never overwrite simulated state.
use super::*;
use crate::{opening, rows};
use c6_core::CityId;
use c6_core::CivicKind;
use c6_sim::runtime::{CivicChoice, Controller};
use c6_sim::state::{GameState, Phase};
use c6_sim::{
    CityOrder, Command, MovementOrder,
    state::{FocusDirective, FocusYield, ProductionItem, QueuePlacement},
};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Debug)]
struct Review {
    player: PlayerId,
    civic: CivicKind,
    choice: CivicChoice,
}

#[derive(Default, Debug)]
struct Recorded(Mutex<VecDeque<Review>>);

impl Controller for Recorded {
    fn civic_completed(&self, _: &GameState, actor: PlayerId, civic: CivicKind) -> CivicChoice {
        let mut reviews = self.0.lock().unwrap();
        if reviews
            .front()
            .is_some_and(|r| (r.player, r.civic) == (actor, civic))
        {
            reviews.pop_front().unwrap().choice
        } else {
            CivicChoice::default()
        }
    }
}

struct Run {
    sim: Simulator,
    units: HashMap<(PlayerId, u32), UnitId>,
    cities: HashMap<(PlayerId, u32), CityId>,
    deferred: HashMap<UnitId, i64>,
    research: std::collections::VecDeque<(String, u32, u32, usize)>,
    controller: Arc<Recorded>,
    research_draw: Option<(u32, u32, usize)>,
    retired: bool,
    pending: Option<(u64, UnitId)>,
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
        if !self.research.is_empty() {
            return Err("missing barbarian research record".into());
        }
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

    fn activate(&mut self) -> Result<()> {
        let barbs = seat(63);
        let mut known = self.sim.state().players().get(barbs).unwrap().techs;
        let mut rng = self.sim.state().rng().gameplay;
        self.sim.activate_selected().map_err(|e| format!("{e:?}"))?;
        let s = self.sim.state();
        if s.active_player() != barbs {
            return Ok(());
        }
        // SetTech runs the fallback after each grant, before camp placement.
        // Reconstruct each candidate set from the independently simulated
        // grants. Check all choices, even if the next grant supersedes one.
        let p = s.players().get(barbs).unwrap();
        let mut techs: Vec<_> = s.rules().techs.iter().collect();
        techs.sort_by_key(|t| t.collection_index);
        for t in &techs {
            if !p.has_tech(t.kind) || known.contains(t.kind.index()) {
                continue;
            }
            known.insert(t.kind.index());
            let pool: Vec<_> = techs
                .iter()
                .filter(|d| {
                    let n = s.technology_node(d);
                    n.available(known, false)
                        && (d.era != c6_rules::Era::Future
                            || (s.research().is_some() && p.technology_revealed(d.kind, n)))
                })
                .collect();
            if pool.is_empty() {
                continue;
            }
            let seed = rng.seed();
            let calls = rng.call_count();
            let choice = pool[rng.draw_index(pool.len())];
            self.research
                .push_back((choice.key.clone(), seed, calls, pool.len()));
        }
        if let Some((want, ..)) = self.research.back()
            && p.current_tech.map(|k| &s.rules().tech(k).key) != Some(want)
        {
            return Err("barbarian research outcome".into());
        }
        Ok(())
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
        for u in units {
            self.sample(u, u["unit_key"].as_str().ok_or("unit key")?)?;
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
                .map(|entry| self.civic(entry))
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
        let n = s.units().iter().count();
        if a["unit_count"] != n {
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
            let Some(&(xp, level, stored, _, _, ref earned)) = sample.experience.as_ref() else {
                return Err("missing experience record".into());
            };
            let Some(&id) = self.units.get(&(seat(sample.owner), sample.id)) else {
                return Err("unbound unit".into());
            };
            let u = s.units().get(id).ok_or("unit missing at checkpoint")?;
            let got = (u.xp, u.level, s.unit_grants(id).stored_promotions);
            if got != (xp, level, stored) {
                return Err(format!(
                    "unit {}/{} (XP,level,stored) expected {:?}, got {got:?}",
                    sample.owner,
                    sample.id,
                    (xp, level, stored)
                )
                .into());
            }
            let mut actual: Vec<_> = u
                .promotions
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
    fn placement(&self, actor: PlayerId, a: &Value) -> Result<c6_sim::state::PolicyPlacement> {
        let s = self.sim.state();
        let p = s.players().get(actor).ok_or("policy owner")?;
        let positions = c6_sim::progression::government::policy_positions(s, p);
        let position = *positions
            .get(number(a, "arg")? as usize)
            .ok_or("missing card slot")?;
        let policy =
            crate::government::card(s.rules(), a["key"].as_str().ok_or("missing policy")?)?;
        Ok(c6_sim::state::PolicyPlacement { policy, position })
    }

    fn civic(&self, name: &Value) -> Result<CivicKind> {
        let name = key(name.as_str().ok_or("missing civic key")?);
        Ok(self
            .sim
            .rules()
            .civics
            .iter()
            .find(|d| d.key.eq_ignore_ascii_case(name))
            .ok_or("unknown civic")?
            .kind)
    }

    // Read only the controller inputs inside one synchronous native call.
    // A review names its own trigger, even for an inspiration inside a move.
    fn inputs(&self, events: &VecDeque<Value>) -> Result<()> {
        let mut reviews = self.controller.0.lock().unwrap();
        for e in events {
            if e["kind"] == "review" && !e["civic"].is_null() && e["owner"] != 63 {
                reviews.push_back(Review {
                    player: seat(number(e, "owner")?),
                    civic: self.civic(&e["civic"])?,
                    choice: CivicChoice::default(),
                });
            } else if let Some(r) = reviews.back_mut() {
                if e["trigger"] == "civic" && seat(number(e, "owner")?) == r.player {
                    r.choice.policies.push(self.placement(r.player, e)?);
                } else if e["kind"] == "input" && !e["civic"].is_null() {
                    if seat(number(e, "owner")?) != r.player || self.civic(&e["civic"])? != r.civic
                    {
                        return Err("wrong civic trigger".into());
                    }
                    r.choice.next = Some(self.civic(&e["key"])?);
                }
            }
        }
        Ok(())
    }

    fn draw(&mut self, a: &Value) -> Result<()> {
        let seed = number(a, "seed")?;
        let count = number(a, "draw")?;
        let bound = number(a, "bound")? as usize;
        let cursor = self.sim.state().rng().gameplay;
        if a["purpose"] == "BT Research Choice" && !self.research.is_empty() {
            if self.research_draw.replace((seed, count, bound)).is_some() {
                return Err("duplicate research draw".into());
            }
            return Ok(());
        }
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

    fn step(&mut self, a: &Value) -> Result<()> {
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
                "activate" => self.activate(),
                "controller" | "ready" => Ok(()),
                "deactivate" => self.end(actor),
                _ => Err(format!("unexpected phase {name}").into()),
            };
        }
        if a["kind"] == "review" {
            if a["civic"].is_null() {
                return Err("policy review outside discovery".into());
            }
            return Ok(());
        }
        if a["kind"] == "input" && !a["civic"].is_null() {
            let actor = seat(number(a, "owner")?);
            if self
                .sim
                .state()
                .players()
                .get(actor)
                .unwrap()
                .civic_queue()
                .last()
                != Some(self.civic(&a["key"])?)
            {
                return Err(format!("missing controller civic {}", a["key"]).into());
            }
            return Ok(());
        }
        if a["trigger"] == "civic" {
            let actor = seat(number(a, "owner")?);
            let s = self.sim.state();
            if !c6_sim::progression::government::placements(s, s.players().get(actor).unwrap())
                .contains(&self.placement(actor, a)?)
            {
                return Err(format!("missing policy {}", a["key"]).into());
            }
            return Ok(());
        }
        if a["kind"] == "effect" {
            // Closing automation already ran. Compare its return instead of
            // executing the counter mutation again on the incoming player.
            let actor = seat(number(a, "owner")?);
            let id = *self
                .units
                .get(&(actor, number(a, "unit")?))
                .ok_or("unbound automatic unit")?;
            if self
                .pending
                .replace((a["event_index"].as_u64().ok_or("missing effect")?, id))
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
            let (event, id) = self.pending.take().ok_or("unexpected unit result")?;
            if a["action"] != event {
                return Err("mispaired result".into());
            }
            if a["after"].is_null() {
                return if self.sim.state().units().get(id).is_none() {
                    Ok(())
                } else {
                    Err("expected unit removal".into())
                };
            }
            if (self.retired || self.deferred.contains_key(&id))
                && !a["starts"]
                    .as_array()
                    .ok_or("missing execution trace")?
                    .is_empty()
            {
                return Err(format!("native executed request {event}").into());
            }
            if let Some(&front) = self.deferred.get(&id)
                && (a["after"]["queue"] != 1 || a["after"]["front"] != front)
            {
                return Err("deferred queue disagrees".into());
            }
            if std::mem::take(&mut self.retired)
                && (a["after"]["queue"] != 0 || a["after"]["front"] != -1)
            {
                return Err("expected native operation to retire".into());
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
            let civic = self.civic(&a["key"])?;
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
                self.issue(actor, Command::Movement(MovementOrder::Cancel { unit }))
            }
            "research" if actor == seat(63) && !self.research.is_empty() => {
                let (choice, seed, calls, bound) = self.research.pop_front().unwrap();
                if self.research_draw.take() != Some((seed, calls, bound))
                    || !key(a["key"].as_str().unwrap()).eq_ignore_ascii_case(&choice)
                {
                    return Err(format!(
                        "predicted {choice} with draw {seed}/{calls}/{bound}, recorded {}",
                        a["key"]
                    )
                    .into());
                }
                Ok(())
            }
            "found_pantheon" => {
                let name = key(a["key"].as_str().ok_or("missing belief")?);
                let belief = s
                    .rules()
                    .beliefs
                    .iter()
                    .find(|b| b.key.eq_ignore_ascii_case(name))
                    .ok_or("unknown belief")?
                    .id;
                self.issue(
                    actor,
                    Command::Religion(c6_sim::ReligionOrder::FoundPantheon { belief }),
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
            "envoy" => self.issue(
                actor,
                Command::Diplomacy(c6_sim::DiplomacyOrder::SendEnvoy {
                    city_state: seat(number(a, "choice")?),
                }),
            ),
            "slot_policy" => {
                let placement = self.placement(actor, a)?;
                self.issue(
                    actor,
                    Command::Progression(c6_sim::ProgressionOrder::EditPolicySlots {
                        clear: vec![],
                        add: vec![placement],
                    }),
                )
            }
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
                orders::research(&self.sim, a).ok_or("unknown research")?,
            ),
            "unit_operation" | "unit_command" | "finish_moves" => {
                if self.pending.is_some() {
                    return Err("unfinished request".into());
                }
                let id = self.sample(
                    &a["before"],
                    a["unit_key"].as_str().ok_or("missing unit type")?,
                )?;
                self.pending = Some((a["event_index"].as_u64().unwrap(), id));
                let replaced = self.deferred.remove(&id);
                if let Some(front) = replaced {
                    if a["before"]["queue"] != 1
                        || a["before"]["front"] != front
                        || a["append"] != 0
                    {
                        return Err("expected a replacement of the deferred order".into());
                    }
                }
                // The native controller queues these requests without
                // starting them when movement is spent. Require replacement
                // before dispatch and check the queue on both sides.
                if a["before"]["moves"] == 0
                    && a["append"] == 0
                    && matches!(
                        a["type_key"].as_str(),
                        Some("UNITOPERATION_FOUND_CITY" | "UNITOPERATION_SWAP_UNITS")
                    )
                {
                    self.deferred
                        .insert(id, a["handler"].as_i64().ok_or("missing handler")?);
                    return Ok(());
                }
                // XP2 MoveTo::CheckComplete immediately retires this request.
                // A replacement with a previous order or spent movement can
                // have queue effects and must still go through dispatch.
                if a["type_key"] == "UNITOPERATION_MOVE_TO"
                    && a["append"] == 0
                    && a["before"]["moves"] == number(&a["before"], "max_moves")? * 256
                    && crate::plot(&a["before"]) == crate::plot(&a["parameters"])
                    && !self
                        .sim
                        .state()
                        .units()
                        .get(id)
                        .unwrap()
                        .has_pending_operation()
                {
                    self.retired = true;
                    return Ok(());
                }
                if a["type_key"] == "UNITOPERATION_FORTIFY"
                    && a["before"]["fortify"] == 2
                    && a["before"]["activity"] == "d0aed661"
                    && a["before"]["queue"] == 0
                {
                    self.retired = true;
                    return Ok(());
                }
                let order = orders::unit(&self.sim, id, a).ok_or("unsupported unit order")?;
                match self.sim.step(actor, order) {
                    Ok(()) => Ok(()),
                    // The tactical controller probes SwapUnits before a move.
                    // Replacing an existing route cancels it even when
                    // the swap handler retires without a Start call.
                    Err(c6_sim::CommandError::Move(ref reason))
                        if reason == "InvalidSwap"
                            && a["type_key"] == "UNITOPERATION_SWAP_UNITS"
                            && a["append"] == 0
                            && a["before"]["moves"] != 0 =>
                    {
                        if self
                            .sim
                            .state()
                            .units()
                            .get(id)
                            .unwrap()
                            .has_pending_operation()
                        {
                            self.issue(
                                actor,
                                Command::Movement(MovementOrder::Cancel { unit: id }),
                            )?;
                        }
                        self.retired = true;
                        Ok(())
                    }
                    // Operations::Activate leaves an unstartable new order
                    // queued if the unit has spent any movement this turn.
                    Err(c6_sim::CommandError::Rule(ref reason))
                        if matches!(
                            (reason.as_str(), a["type_key"].as_str()),
                            (
                                "missing harvest technology",
                                Some(
                                    "UNITOPERATION_REMOVE_FEATURE"
                                        | "UNITOPERATION_HARVEST_RESOURCE"
                                )
                            ) | ("unit cannot take this order", Some("UNITOPERATION_FORTIFY"))
                        ) && (a["before"]["queue"] == 0 || replaced.is_some())
                            && a["before"]["moves"] != 0 =>
                    {
                        if number(&a["before"], "moves")? < number(&a["before"], "max_moves")? * 256
                        {
                            self.deferred.insert(id, i64::from(number(a, "handler")?));
                        } else {
                            self.retired = true;
                        }
                        Ok(())
                    }
                    Err(e) => Err(format!("{e:?}").into()),
                }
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
        pending: None,
        controller: Arc::default(),
        research_draw: None,
        retired: false,
        research: Default::default(),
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
    let mut events = std::collections::VecDeque::new();
    let mut i = 0;
    while let Some(row) = events.pop_front().map(Ok).or_else(|| rows.next()) {
        let a: Value = row?;
        i += 1;
        if a["name"] == "activate"
            || a["name"] == "deactivate"
            || a["kind"] == "action" && a.get("before").is_some()
        {
            if !events.is_empty() {
                return Err("overlapping native scopes".into());
            }
            loop {
                let e = rows.next().ok_or("missing native return")??;
                let end = match a["name"].as_str() {
                    Some("activate") => e["name"] == "controller",
                    Some("deactivate") => e["name"] == "closed",
                    _ => e["kind"] == "result" && e["action"] == a["event_index"],
                };
                events.push_back(e);
                if end {
                    break;
                }
            }
            run.inputs(&events)?;
        }
        let kind = a["type_key"]
            .as_str()
            .or_else(|| a["name"].as_str())
            .or_else(|| a["kind"].as_str())
            .unwrap();
        if terminal {
            if a["kind"] != "footer"
                || a["frames"] != frame_count
                || rows.next().is_some()
                || saves.next().is_some()
                || !events.is_empty()
                || run.pending.is_some()
                || !run.research.is_empty()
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
            if let Some(review) = run.controller.0.lock().unwrap().front() {
                return Err(format!("unconsumed {review:?}").into());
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
