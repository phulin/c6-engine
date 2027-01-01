//! Stop at the first disagreement. Later inputs never overwrite simulated state.
use super::controller::{Recorded, civic, number, policy_command};
use super::*;
use crate::{opening, rows};
use c6_core::CityId;
use c6_sim::state::{
    GameState, Phase,
    diplomacy::{DiplomaticMission, Representation},
    works::{Slot, Venue, WorkIdentity},
};
use c6_sim::{
    CityOrder, Command, DiplomacyOrder, MovementOrder,
    state::{FocusDirective, FocusYield, ProductionItem, QueuePlacement},
};
use std::{io::Write, path::Path, sync::Arc};

#[path = "congress.rs"]
mod congress;
#[path = "raids.rs"]
mod raids;
#[path = "spies.rs"]
mod spies;

enum Subject {
    Unit(UnitId, Option<(i64, bool)>),
    DelayedMove(Value),
    NestedUnit(UnitId),
    OpeningRebase(UnitId),
    ReturnedLevy(String),
    Spy(spies::Call),
}

struct Run {
    schedule: c6_ai::npc::schedule::Schedule,
    spies: HashMap<(PlayerId, u32), u16>,
    sim: Simulator,
    units: Units,
    cities: HashMap<(PlayerId, u32), CityId>,
    works: HashMap<u32, WorkIdentity>,
    controller: Arc<Recorded>,
    pending: Option<(u64, Subject)>,
    delayed_moves: BTreeSet<UnitId>,
    departed_moves: BTreeSet<UnitId>,
    displaced_moves: BTreeSet<UnitId>,
}

impl Run {
    // A captured city keeps its simulator ID, but its native handle
    // belongs to the new owner. Retire the old binding before matching.
    fn city(&mut self, actor: PlayerId, local: u32) -> Result<CityId> {
        let cities = self.sim.state().cities();
        self.cities
            .retain(|&(owner, _), id| cities.get(*id).is_some_and(|city| city.owner == owner));
        if let Some(&id) = self.cities.get(&(actor, local)) {
            return Ok(id);
        }
        let mut new = self
            .sim
            .state()
            .cities()
            .iter()
            .filter(|(id, c)| c.owner == actor && !self.cities.values().any(|v| v == id));
        let (id, _) = new.next().ok_or("missing city")?;
        if new.next().is_some() {
            return Err("ambiguous city".into());
        }
        self.cities.insert((actor, local), id);
        Ok(id)
    }

    fn sample(&mut self, b: &Value, kind: &str) -> Result<UnitId> {
        let actor = seat(number(b, "owner")?);
        let local = number(b, "id")?;
        let id = self.bind_unit(actor, local, b, kind)?;
        self.check(id, &serde_json::from_value(b.clone())?)?;
        Ok(id)
    }

    fn bind_unit(&mut self, actor: PlayerId, local: u32, b: &Value, kind: &str) -> Result<UnitId> {
        let s = self.sim.state();
        let id = match self.units.get(&(actor, local)) {
            Some(&id) => id,
            None => {
                let matches = s.units().iter().filter(|(id, u)| {
                    u.owner == actor
                        && u.plot == crate::plot(b)
                        && s.rules().unit(u.kind).key.eq_ignore_ascii_case(key(kind))
                        && !self.units.values().any(|bound| bound == id)
                });
                let mut candidates = matches.map(|(id, _)| id);
                let first = candidates.next().ok_or_else(|| {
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
                // Two identical new units can occupy the same city before
                // the second is displaced. The low half of a native unit
                // handle names its owner-local roster slot, including holes.
                let id = if let Some(second) = candidates.next() {
                    let slot = (local & 0xffff) as usize;
                    let Some((index, c6_sim::state::UnitInstance::Unit(bound))) = s
                        .players()
                        .get(actor)
                        .and_then(|p| p.next_unit_instance(slot))
                    else {
                        return Err(format!("missing {kind} at {actor:?}/{local}").into());
                    };
                    if index != slot
                        || ![first, second]
                            .into_iter()
                            .chain(candidates)
                            .any(|id| id == bound)
                    {
                        return Err(format!("ambiguous {kind} at {actor:?}/{local}").into());
                    }
                    bound
                } else {
                    first
                };
                self.units.insert((actor, local), id);
                id
            }
        };
        Ok(id)
    }

    // A unit can be created and removed between samples, e.g. a
    // captured Builder. Its delayed roster slot still identifies it.
    fn check_delayed(&self, owner: PlayerId, local: u32, unit: &Value, name: &str) -> Result<()> {
        let state = self.sim.state();
        let (kind, hp) = state
            .players()
            .get(owner)
            .and_then(|p| p.delayed_unit_at((local & 0xffff) as usize))
            .ok_or_else(|| format!("missing delayed unit {owner:?}/{local} {name}"))?;
        if unit["damage"] != 100 - hp.max(0)
            || !state.rules().unit(kind).key.eq_ignore_ascii_case(key(name))
        {
            return Err(format!("unexpected delayed unit {kind:?} with {hp} HP").into());
        }
        Ok(())
    }

    fn check(&self, id: UnitId, row: &Sample) -> Result<()> {
        let got = actual(self.sim.state().units().get(id));
        let want = expected(row);
        let n = if want[0] < 0 && self.sim.state().units().get(id).is_none() {
            1
        } else {
            FIELDS.len()
        };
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
            // The enclosing operation has completed before a nested
            // result is read. Later rolls are checked at their own rows.
            && (u64::from(cursor.call_count()) < expected
                || u64::from(cursor.call_count()) > expected
                    && !matches!(self.pending, Some((_, Subject::NestedUnit(_) | Subject::ReturnedLevy(_) | Subject::OpeningRebase(_)))))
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
        if actor == seat(63) {
            self.finish_raids(actor)?;
        }
        self.departed_moves.clear();
        self.displaced_moves.clear();
        if !self.delayed_moves.is_empty() {
            return Err("uncleared move on a delayed unit".into());
        }
        // Windows records changes, but keeping the current government
        // after a civic unlock emits no order (56, Divine Right, turn 130).
        if self
            .sim
            .obligations(actor)
            .contains(&c6_sim::Obligation::ConsiderGovernment)
        {
            self.issue(
                actor,
                Command::Progression(c6_sim::ProgressionOrder::ConsiderGovernment),
            )?;
        }
        // The AI can leave production empty and can leave a slot vacant
        // after a dark-age card expires (Windows 52, Theology, turn 121).
        // An order can also finish a civic after the AI has chosen research.
        // Windows 56 ends turn 458 with an empty queue, checked at the save.
        let pending = self.sim.obligations(actor);
        let end = if !pending.is_empty()
            && pending.iter().all(|o| {
                matches!(
                    o,
                    c6_sim::Obligation::ChooseProduction(_)
                        | c6_sim::Obligation::ChoosePolicies
                        | c6_sim::Obligation::ChooseCivic
                )
            }) {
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
        let mut roster = BTreeSet::new();
        let mut dead = 0;
        let mut off_map = 0;
        for u in units {
            // Dead and expended units can remain in a save until roster cleanup.
            // A levy can return and be removed during the same city capture.
            // A defeated owner has no live roster to bind it against.
            if u["x"] == -9999 && u["y"] == -9999 && u["unit_key"] != "UNIT_SPY" {
                let handle = (seat(number(u, "owner")?), number(u, "id")?);
                // Failed InitUnit placement leaves a live off-map unit.
                // Verify its actual roster slot and counters on every save.
                let slot = (handle.1 & 0xffff) as usize;
                let s = self.sim.state();
                if let Some((index, c6_sim::state::UnitInstance::Unit(id))) = s
                    .players()
                    .get(handle.0)
                    .and_then(|p| p.next_unit_instance(slot))
                    && index == slot
                    && let Some(unit) = s.units().get(id)
                    && unit.plot.is_none()
                {
                    let name = u["unit_key"].as_str().ok_or("unit key")?;
                    if !s
                        .rules()
                        .unit(unit.kind)
                        .key
                        .eq_ignore_ascii_case(key(name))
                        || self.units.insert(handle, id).is_some_and(|prev| prev != id)
                        || !roster.insert(id)
                    {
                        return Err(format!("wrong off-map unit at {handle:?}").into());
                    }
                    self.check(id, &serde_json::from_value(u.clone())?)?;
                    continue;
                }
                if u["damage"] != 100
                    && !self.units.contains_key(&handle)
                    && !self
                        .sim
                        .state()
                        .players()
                        .get(handle.0)
                        .is_some_and(|p| !p.alive)
                {
                    self.check_delayed(
                        handle.0,
                        handle.1,
                        u,
                        u["unit_key"].as_str().ok_or("unit key")?,
                    )?;
                }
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
                if u["x"] == -9999 && u["y"] == -9999 {
                    let owner = seat(number(u, "owner")?);
                    let local = number(u, "id")?;
                    if let Some(&slot) = self.spies.get(&(owner, local))
                        && self.agent(owner, slot).is_none()
                    {
                        // The mission killed the agent. Its off-map unit
                        // survives in the old slot until end-turn cleanup.
                        self.spies.remove(&(owner, local));
                        dead += 1;
                        continue;
                    }
                }
                let slot = self.bind_spy(u)?;
                // A live spy with no location still occupies a roster slot.
                off_map += usize::from(
                    !self
                        .agent(seat(number(u, "owner")?), slot)
                        .unwrap()
                        .on_map(),
                );
            } else {
                let id = self.sample(u, u["unit_key"].as_str().ok_or("unit key")?)?;
                if !roster.insert(id) {
                    return Err(format!("duplicate native binding for {id:?}").into());
                }
            }
        }
        let s = self.sim.state();
        let mut expected = BTreeMap::new();
        for camp in a["camps"].as_array().ok_or("missing camp requests")? {
            let p = coordinate(number(camp, "x")?, number(camp, "y")?)?;
            expected.insert(p.index(), camp["requests"].clone());
        }
        let mut actual = BTreeMap::new();
        for t in s.tribes().iter().filter(|t| t.alive && t.needed != [0; 4]) {
            let (_, tags) = t.recruitment(s.game_speed());
            let needed: Vec<_> = tags
                .into_iter()
                .zip(t.needed)
                .flat_map(|(tag, n)| std::iter::repeat_n(crate::recruit::native_tag(tag), n.into()))
                .collect();
            actual.insert(t.camp.index(), json!(needed));
        }
        if actual != expected {
            return Err(format!(
                "camp requests expected {} got {}",
                json!(expected),
                json!(actual)
            )
            .into());
        }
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
            let extra: Vec<_> = s
                .units()
                .iter()
                .filter(|(id, _)| !roster.contains(id))
                .map(|(id, u)| {
                    let native = self
                        .units
                        .iter()
                        .find_map(|(key, v)| (*v == id).then_some(key.1));
                    (u.owner, native, u.kind, u.plot.index())
                })
                .collect();
            return Err(format!("expected {} roster entries, got {} including {dead} pending removals, extra units {extra:?}",a["unit_count"],n+dead).into());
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
        for (owner, (titles, posts)) in f.governors.iter().enumerate() {
            let spent = posts.iter().map(|post| post.2.len()).sum::<usize>();
            let actual = s.players().get(seat(owner as u32)).unwrap().governor_titles;
            if spent + usize::from(actual) != usize::from(*titles) {
                return Err(format!("seat {owner} governor titles: {titles} granted, {spent} spent, got {actual} available").into());
            }
        }
        for sample in &f.units {
            let handle = (seat(sample.owner), sample.id);
            if sample.x == -9999
                && sample.y == -9999
                && sample.unit_key != "UNIT_SPY"
                && !self
                    .units
                    .get(&handle)
                    .is_some_and(|&id| s.units().get(id).is_some())
            {
                continue;
            }
            let Some(&(xp, level, stored, _, _, ref earned)) = sample.experience.as_ref() else {
                return Err("missing experience record".into());
            };
            let promotions = if sample.unit_key == "UNIT_SPY" {
                if sample.x == -9999 && sample.y == -9999 && !self.spies.contains_key(&handle) {
                    let count = s
                        .players()
                        .get(handle.0)
                        .and_then(|p| p.departed_spy_promotions((sample.id & 0xffff) as usize));
                    if count != Some(earned.len() as u32) {
                        return Err(format!("missing or mismatched departed spy {handle:?}").into());
                    }
                    continue;
                }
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
            let mut check = |item: &String, got: i64| -> Result<()> {
                let expected = balances
                    .remove(&(raw, native, item.clone()))
                    .unwrap_or_default();
                if expected != got {
                    return Err(format!(
                        "production {raw}/{native} {item} expected {expected}/6400 got {got}/6400"
                    )
                    .into());
                }
                Ok(())
            };
            // Windows stores an account per type, including automatic
            // repair credits and work suspended on the district itself.
            for d in &r.districts {
                check(
                    &d.key,
                    c6_sim::economy::district_progress_q8(s, c, d.kind) * 25,
                )?;
            }
            for b in &r.buildings {
                check(
                    &b.key,
                    c6_sim::economy::building_progress_q8(s, c, b.kind) * 25,
                )?;
            }
            for order in c
                .queue
                .iter()
                .chain(&c.suspended)
                .filter(|o| o.has_balance())
            {
                let item = match order.item {
                    Unit(k) | Formation { kind: k, .. } => &r.unit(k).key,
                    Wonder { kind, .. } => &r.wonder(kind).key,
                    Project(k) => &r.project(k).key,
                    Building(_) | RepairBuilding(_) | District { .. } | RepairDistrict(_) => {
                        continue;
                    }
                };
                check(
                    item,
                    i64::from(order.progress) * 64 + i64::from(order.fraction),
                )?;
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
    fn deal(&mut self, actor: PlayerId, row: &Value) -> Result<()> {
        use c6_sim::diplomacy::deals::{DURATION, Order};
        use c6_sim::state::diplomacy::{CitySettlement, CityTerm, Exchange::*, Terms};
        // Either participant can be taking its turn when negotiations
        // conclude. Items encode the actual transfer directions.
        let target = seat(number(row, "target")?);
        let (actor, target) = if self.sim.state().active_player() == target {
            (target, actor)
        } else {
            (actor, target)
        };
        let mut terms = Terms::default();
        let mut joint_signers = [false; 2];
        let mut allies = [false; 2];
        for item in row["items"].as_array().ok_or("missing working deal")? {
            let from = seat(number(item, "from")?);
            let to = seat(number(item, "to")?);
            let give = from == actor && to == target;
            let payment = if give {
                &mut terms.give
            } else if from == target && to == actor {
                &mut terms.request
            } else {
                return Err(format!("unexpected deal direction {from:?} to {to:?}").into());
            };
            let direction = |out, incoming| if give { out } else { incoming };
            let duration = number(item, "duration")?;
            terms.exchange_order.push(
                match (item["type"].as_str(), item["subtype"].as_str(), duration) {
                    (Some("05eb0df7"), _, 0) => {
                        payment.gold = number(item, "amount")?;
                        direction(GiveGold, RequestGold)
                    }
                    (Some("05eb0df7"), _, DURATION) => {
                        payment.gold_per_turn = number(item, "amount")?.try_into()?;
                        direction(GiveGoldPerTurn, RequestGoldPerTurn)
                    }
                    (Some("d384eeb7"), Some(subtype), 0) => {
                        let Some([0x234988cf, 3, 0, 0, local]) =
                            item["parameters"].as_str().and_then(orders::wire_words)
                        else {
                            return Err("invalid city deal parameters".into());
                        };
                        // A cession keeps the city in the recipient's roster.
                        // Returns and voluntary transfers use the sender's ID.
                        match subtype {
                            "00000000" => {
                                payment.cities.push(self.city(from, local)?);
                                direction(GiveCity, RequestCity)
                            }
                            "00000001" | "00000002" => {
                                let (occupier, settlement) = if subtype == "00000001" {
                                    (to, CitySettlement::Cede)
                                } else {
                                    (from, CitySettlement::Return)
                                };
                                terms.peace.get_or_insert_default().push(CityTerm {
                                    city: self.city(occupier, local)?,
                                    occupier,
                                    settlement,
                                });
                                PeaceCity
                            }
                            _ => return Err(format!("unknown city deal subtype {subtype}").into()),
                        }
                    }
                    (Some("9cadb110"), _, 0) => {
                        // Captive identifies a prisoner by the original owner's
                        // citizen name index, independent of unit or spy slots.
                        let Some([0x234988cf, 2, 0, 0, name]) =
                            item["parameters"].as_str().and_then(orders::wire_words)
                        else {
                            return Err("invalid captive deal parameters".into());
                        };
                        let owner = self
                            .sim
                            .state()
                            .players()
                            .get(to)
                            .ok_or("missing spy owner")?;
                        let slot = owner
                            .captives_held_by(from)
                            .find(|&i| {
                                self.agent(to, i)
                                    .and_then(|spy| spy.citizen)
                                    .is_some_and(|id| u32::from(id.0) == name)
                            })
                            .ok_or_else(|| {
                                format!("missing captive {name} from {to:?} held by {from:?}")
                            })?;
                        payment.captives.push(slot);
                        direction(GiveCaptive, RequestCaptive)
                    }
                    (Some("7b595c2d"), _, 0) => {
                        // GreatWork::GetValueType is the global work index,
                        // bound at creation, independent of its current venue.
                        let Some([0x234988cf, 2, 0, 0, id]) =
                            item["parameters"].as_str().and_then(orders::wire_words)
                        else {
                            return Err("invalid Great Work deal parameters".into());
                        };
                        payment
                            .works
                            .push(*self.works.get(&id).ok_or("unbound Great Work in deal")?);
                        direction(GiveWork, RequestWork)
                    }
                    (Some("89431d84"), _, 0) => {
                        payment.favor = number(item, "amount")?.try_into()?;
                        direction(GiveFavor, RequestFavor)
                    }
                    (Some("c03f9783"), _, 0 | DURATION) => {
                        let r = self
                            .sim
                            .rules()
                            .resources
                            .iter()
                            .find(|r| item["resource"] == r.key)
                            .ok_or("unknown resource")?;
                        payment
                            .resources
                            .push((r.kind, number(item, "amount")?.try_into()?));
                        direction(GiveResource, RequestResource)
                    }
                    // The two treaty items end the war once, before
                    // the exchange of payments, regardless of item order.
                    (Some("00000000"), Some("209afa81"), 10) => {
                        terms.peace.get_or_insert_default();
                        continue;
                    }
                    (Some("00000000"), Some("6932036b"), DURATION) => {
                        use c6_rules::Alliance as Kind;
                        let Some([0x234988cf, 2, 0, 0, index]) =
                            item["parameters"].as_str().and_then(orders::wire_words)
                        else {
                            return Err("invalid alliance parameters".into());
                        };
                        // Alliances table order in the XP2 gameplay database.
                        let kind = match index {
                            0 => Kind::Research,
                            1 => Kind::Cultural,
                            2 => Kind::Economic,
                            3 => Kind::Military,
                            4 => Kind::Religious,
                            _ => return Err(format!("unknown alliance {index}").into()),
                        };
                        if allies[give as usize] || *terms.alliance.get_or_insert(kind) != kind {
                            return Err("inconsistent alliance items".into());
                        }
                        allies[give as usize] = true;
                        if allies[!give as usize] {
                            continue;
                        }
                        Alliance
                    }
                    (Some("00000000"), Some("236dda8a"), DURATION) => {
                        use c6_sim::state::diplomacy::{WarAgreement, WarCause};
                        let Some([0x234988cf, 2, 0, 0, opponent]) =
                            item["parameters"].as_str().and_then(orders::wire_words)
                        else {
                            return Err("invalid joint war parameters".into());
                        };
                        // Without an explicit war type, the agreement uses
                        // the formal war justification of either party.
                        let war = WarAgreement {
                            target: seat(opponent),
                            cause: WarCause::Formal,
                        };
                        if joint_signers[give as usize]
                            || *terms.joint_war.get_or_insert(war) != war
                        {
                            return Err("inconsistent joint war items".into());
                        }
                        joint_signers[give as usize] = true;
                        continue;
                    }
                    (Some("00000000"), Some("f18dfd9a"), DURATION) => {
                        payment.open_borders = true;
                        direction(GiveOpenBorders, RequestOpenBorders)
                    }
                    _ => return Err(format!("unsupported deal item {item}").into()),
                },
            );
        }
        if allies[0] != allies[1] {
            return Err("missing alliance partner".into());
        }
        if joint_signers[0] != joint_signers[1] {
            return Err("missing joint war partner".into());
        }
        self.issue(actor, Command::Deal(Order::Offer { to: target, terms }))?;
        self.issue(target, Command::Deal(Order::Accept { from: actor }))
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
        // A newly independent city can move its inherited works before
        // its first save boundary (Windows 56, 1860222).
        let src = self.city(actor, number(f, "262cb79e")?)?;
        let venue = self.venue(number(f, "84dbad68")?)?;
        let identity = *self
            .works
            .get(&number(f, "dc6e26b0")?)
            .ok_or("unbound Great Work")?;
        let source = self
            .sim
            .state()
            .cities()
            .get(src)
            .ok_or("lost Great Work city")?;
        // RemoveGreatWork can fail after a trade. In that case Windows
        // acknowledges the request immediately, with no move signal.
        let work = source.works.iter().find(|w| w.identity() == Some(identity));
        let moved = number(a, "processed_at")? > number(a, "event_index")? + 1;
        let from = match (work, moved) {
            (None, false) => return Ok(()),
            (Some(work), true) if work.slot.venue == venue => work.slot,
            _ => return Err("Great Work source disagrees with Windows move".into()),
        };
        let to = Slot {
            city: self.city(actor, number(f, "e5f2cf9b")?)?,
            venue: self.venue(number(f, "b18e6fa8")?)?,
            index: number(f, "2baddf94")?.try_into()?,
        };
        self.issue(
            actor,
            Command::GreatWork(c6_sim::progression::works::Order::Move { from, to }),
        )
    }

    fn step(&mut self, a: &Value) -> Result<()> {
        if a.get("scope").is_some() && super::controller::is_input(a) {
            return Err(format!(
                "missing callback {} for native seat {} ({}, scope {})",
                a["name"],
                a["owner"],
                a.get("key").unwrap_or(&a["civic"]),
                a["scope"]
            )
            .into());
        }
        if a["kind"] == "grant" {
            // The command or activation has already awarded these titles.
            let actor = seat(number(a, "owner")?);
            let available = self
                .sim
                .state()
                .players()
                .get(actor)
                .ok_or("missing grant recipient")?
                .governor_titles;
            if u32::from(available) < number(a, "titles")? {
                return Err(format!("missing governor title grant for {actor:?}").into());
            }
            return Ok(());
        }
        if a["kind"] == "work_created" {
            return self.bind_work(a);
        }
        if a["kind"] == "congress" {
            return self.congress(a);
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
            return match name {
                "selected"
                    if matches!(self.sim.state().phase(), Phase::Starting | Phase::Finished)
                        || a["step"] == 0 =>
                {
                    Ok(())
                }
                "activate" if a["step"] == 0 => Ok(()),
                "activate" => self
                    .sim
                    .activate_selected()
                    .map_err(|e| format!("{e:?}").into()),
                "controller" if actor == seat(63) => self.raids(actor),
                "controller" | "ready" => Ok(()),
                "deactivate" => self.end(actor),
                _ => Err(format!("unexpected phase {name}").into()),
            };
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
                Call::Issue(order) => {
                    // Moving Amani can change a patron and expel units. The
                    // recording includes the resulting automatic queue clears.
                    let moving: Vec<_> = s
                        .units()
                        .iter()
                        .filter_map(|(id, u)| {
                            (u.owner == actor
                                && matches!(
                                    u.orders.kind(),
                                    Some(c6_sim::state::UnitOperation::MoveTo { .. })
                                ))
                            .then_some(id)
                        })
                        .collect();
                    self.issue(actor, Command::Progression(order))?;
                    self.displaced_moves
                        .extend(moving.into_iter().filter(|&id| {
                            self.sim
                                .state()
                                .units()
                                .get(id)
                                .is_some_and(|u| !u.has_pending_operation())
                        }));
                }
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
        // These are nested consequences of a declaration or envoy change.
        // DeclareWarOn is recorded before CanDeclareWarOn runs.
        if a["name"] == "declare_war" {
            let actor = seat(number(a, "owner")?);
            let s = self.sim.state();
            use c6_sim::state::diplomacy::WarCause::*;
            let target = seat(number(a, "choice")?);
            let cause = match a["arg"].as_i64().ok_or("missing declaration cause")? as i32 {
                1348783716 => Some(Suzerain(s.suzerain(actor).ok_or("missing suzerain")?)),
                -82274681 => Some(DefensivePact),
                32824901 => Some(Emergency),
                _ => None,
            };
            if let Some(cause) = cause {
                let war = s.diplomacy().get(actor, target);
                // A defensive pact can call in an ally of the aggressor.
                // AreTeamsFriendly vetoes that declaration.
                if cause == DefensivePact && c6_sim::diplomacy::teams_friendly(s, actor, target) {
                    return if war.at_war {
                        Err("defensive pact overrode friendship".into())
                    } else {
                        Ok(())
                    };
                }
                // Opposing city-states can both declare in one call. Each
                // follows its own patron, but SetAtWar stores only the last
                // initiator. Verify both patrons in the overwritten direction.
                let reciprocal = matches!(cause, Suzerain(patron)
                    if war.war_changed_turn == s.turn()
                        && s.is_at_war(patron, target)
                        && s.suzerain(target).is_some_and(|other|
                            s.is_at_war(other, actor)
                                && s.diplomacy().get(target, actor).initiated_war == Some(Suzerain(other))));
                return if war.at_war && (war.initiated_war == Some(cause) || reciprocal) {
                    Ok(())
                } else {
                    Err(format!(
                        "expected {actor:?} to join war against {target:?} via {cause:?}, got {:?}",
                        war.initiated_war
                    )
                    .into())
                };
            }
        }
        if super::controller::automatic_peace(a) {
            let actor = seat(number(a, "owner")?);
            let target = seat(number(a, "choice")?);
            let state = self.sim.state();
            // UpdateSuzerain attempts peace with every hostile minor.
            // CanMakePeaceWith rejects the call while its patron is an enemy.
            let veto = a["flag"] == 0
                && state
                    .suzerain(target)
                    .is_some_and(|patron| state.is_at_war(actor, patron));
            if state.is_at_war(actor, target)
                && !veto
                && !(state.diplomacy().get(actor, target).war_changed_turn == state.turn()
                    && self.controller.redeclared(a))
            {
                return Err(format!("expected peace between {actor:?} and {target:?}").into());
            }
            return Ok(());
        }
        // ReturnLeviedMilitary replaces the borrowed units during
        // an envoy or governor change. Their new handles first appear in FinishMoves.
        if a["name"] == "finish_moves" && a["callers"].get(1).is_some_and(|site| site == "2ed308") {
            let kind = a["unit_key"].as_str().ok_or("missing levy unit type")?;
            if self.pending.is_some() {
                return Err("overlapping levy return".into());
            }
            self.pending = Some((
                a["event_index"].as_u64().ok_or("missing levy return")?,
                Subject::ReturnedLevy(kind.to_owned()),
            ));
            return Ok(());
        }
        // An AI claim is paid automatically when its points cross the
        // threshold during activation. Validate the resulting recruitment.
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
            // Newly recruited partisans first appear here. The enclosing
            // operation already spent their moves, so check the result row.
            let id = self.bind_unit(
                actor,
                number(a, "unit")?,
                &a["before"],
                a["unit_key"]
                    .as_str()
                    .ok_or("missing automatic unit kind")?,
            )?;
            if self
                .pending
                .replace((
                    a["event_index"].as_u64().ok_or("missing effect")?,
                    if a["phase"] == "opening" && a["callers"].get(2).is_some_and(|v| v == "379a5e")
                    {
                        Subject::OpeningRebase(id)
                    } else {
                        Subject::NestedUnit(id)
                    },
                ))
                .is_some()
            {
                return Err("overlapping effects".into());
            }
            return Ok(());
        }
        // XP2 recalls a trader inside the declaration, before resolving
        // allies and their random draws. The simulator has already returned
        // from the entire declaration. Check the recall as a nested result.
        if super::controller::trader_recall(a) {
            let actor = seat(number(a, "owner")?);
            let id = *self
                .units
                .get(&(actor, number(a, "unit")?))
                .ok_or("unbound recalled trader")?;
            if self.pending.is_some()
                || c6_sim::economy::trade::is_active_trader(self.sim.state(), id)
            {
                return Err("expected trader recall".into());
            }
            self.pending = Some((
                a["event_index"].as_u64().ok_or("missing recall")?,
                Subject::NestedUnit(id),
            ));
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
            let (id, request) = match subject {
                Subject::NestedUnit(id) => (id, None),
                Subject::OpeningRebase(id) => {
                    // Disabled airfields evacuate before the opening movement refresh.
                    // Check the exhaustion and the refreshed budget independently.
                    let mut sample: Sample = serde_json::from_value(a["after"].clone())?;
                    let state = self.sim.state();
                    if sample.moves != 0 || state.flight(id).is_none_or(|f| f.patrol.is_some()) {
                        return Err("invalid automatic rebase".into());
                    }
                    sample.moves =
                        c6_core::MovementPoints::from_whole(number(&a["after"], "max_moves")?).q8();
                    return self.check(id, &sample);
                }
                Subject::ReturnedLevy(kind) => return self.sample(&a["after"], &kind).map(|_| ()),
                Subject::DelayedMove(expected) => {
                    if a["starts"] != json!([]) || a["after"] != expected {
                        return Err("move on a delayed unit started or changed the unit".into());
                    }
                    return Ok(());
                }
                Subject::Spy(call) => return self.spy_return(call, a),
                Subject::Unit(id, request) => (id, request),
            };
            if let Some((handler, started)) = request {
                let starts = a["starts"].as_array().ok_or("missing operation trace")?;
                if started == starts.is_empty() {
                    return Err(format!(
                        "operation start expected {}, got {started}",
                        !starts.is_empty()
                    )
                    .into());
                }
                if !started {
                    let u = self
                        .sim
                        .state()
                        .units()
                        .get(id)
                        .ok_or("unstarted operation removed unit")?;
                    let queued = u.has_pending_operation();
                    let front = if queued { handler } else { -1 };
                    if a["after"]["queue"] != usize::from(queued) || a["after"]["front"] != front {
                        return Err(
                            format!("expected front {}, got {front}", a["after"]["front"]).into(),
                        );
                    }
                }
            }
            if a["after"].is_null() {
                return if self.sim.state().units().get(id).is_none() {
                    Ok(())
                } else {
                    Err("expected unit removal".into())
                };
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
        let active = s.active_player();
        let recipient_turn = name == "deal" && seat(number(a, "target")?) == active
            || name == "friendship" && seat(number(a, "choice")?) == active;
        if (actor != active && !recipient_turn) || a["turn"] != s.turn() {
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
                if name == "cancel_move"
                    && (self.delayed_moves.remove(&unit)
                        || self.departed_moves.remove(&unit)
                        || self.displaced_moves.remove(&unit))
                {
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
            "make_peace" => self.issue(
                actor,
                Command::Diplomacy(DiplomacyOrder::MakePeace {
                    target: seat(number(a, "choice")?),
                }),
            ),
            // Windows records both sides of an agreed declaration.
            // The first call belongs to the active player, the second to the respondent.
            "friendship" if a["flag"] == 1 => {
                use c6_sim::diplomacy::deals::Order;
                let other = seat(number(a, "choice")?);
                let order = if actor == active {
                    Order::Offer {
                        to: other,
                        terms: c6_sim::state::diplomacy::Terms {
                            friendship: true,
                            ..Default::default()
                        },
                    }
                } else {
                    Order::Accept { from: other }
                };
                self.issue(actor, Command::Deal(order))
            }
            "denounce" if a["flag"] == 1 => self.issue(
                actor,
                Command::Diplomacy(DiplomacyOrder::Denounce {
                    target: seat(number(a, "choice")?),
                }),
            ),
            "declare_war" => {
                use c6_sim::state::diplomacy::WarCause::*;
                // Types.Hash in the Windows gameplay database (KIND_WAR).
                let target = seat(number(a, "choice")?);
                let cause = match a["arg"].as_i64().ok_or("missing declaration cause")? as i32 {
                    1133958949 => Surprise,
                    1941490022 => Formal,
                    166064814 => Holy,
                    1970445516 => Reconquest,
                    -566258 => Liberation,
                    290135188 => Protectorate,
                    567508968 => Colonial,
                    1167699519 => Territorial,
                    -682098451 => GoldenAge,
                    954940652 => Retribution,
                    -1420171028 => Ideological,
                    other => return Err(format!("unsupported war cause {other}").into()),
                };
                self.issue(
                    actor,
                    Command::Diplomacy(DiplomacyOrder::DeclareWarWithCause { target, cause }),
                )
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
                    self.city(actor, local)?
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
            "deal" => self.deal(actor, a),
            "production_clear" => {
                let city = self.city(actor, number(a, "city")?)?;
                let s = self.sim.state();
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
                if name == "unit_operation" && a["append"] != 0 {
                    return Err("unsupported appended unit operation".into());
                }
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
                let event = a["event_index"].as_u64().ok_or("missing request")?;
                // Manager::Add clears a replacement queue before looking
                // up its handler. NO_OPERATION therefore can cancel a move.
                if name == "unit_operation"
                    && a["handler"] == -1
                    && a["hash"] == "00000000"
                    && a["parameters"].is_null()
                    && a["mode"] == 0
                    && a["append"] == 0
                {
                    let before = &a["before"];
                    let unit = self.sim.state().units().get(id).ok_or("missing unit")?;
                    match unit.orders.kind() {
                        None if before["queue"] == 0 && before["front"] == -1 => {}
                        Some(c6_sim::state::UnitOperation::MoveTo { .. })
                            if before["queue"] == 1 && before["front"] == 19 =>
                        {
                            self.issue(
                                actor,
                                Command::Movement(MovementOrder::Cancel { unit: id }),
                            )?;
                        }
                        _ => return Err("unexpected queue before NO_OPERATION".into()),
                    }
                    self.pending = Some((event, Subject::Unit(id, Some((-1, false)))));
                    return Ok(());
                }
                // Tactical::ExecutePromotions clears the operation queue directly.
                // This XP2 call site emits no UnitOperationsCleared event.
                if a["type_key"] == "UNITCOMMAND_PROMOTE"
                    && a["callers"].get(0).is_some_and(|c| c == "506d90")
                {
                    if a["before"]["queue"] != 0 {
                        return Err("expected tactical promotion to clear orders".into());
                    }
                    let unit = self
                        .sim
                        .state()
                        .units()
                        .get(id)
                        .ok_or("missing promotion unit")?;
                    if unit.has_pending_operation() {
                        self.issue(
                            actor,
                            Command::Movement(MovementOrder::ClearForPromotion { unit: id }),
                        )?;
                    }
                }
                // A newly trained partner can be consumed before its first
                // sample. The low half of the handle is its owner-local slot.
                if matches!(
                    a["type_key"].as_str(),
                    Some(
                        "UNITCOMMAND_ENTER_FORMATION"
                            | "UNITCOMMAND_FORM_CORPS"
                            | "UNITCOMMAND_FORM_ARMY"
                    )
                ) {
                    let partner = number(&a["parameters"], "target_id")?;
                    if !self.units.contains_key(&(actor, partner)) {
                        let slot = (partner & 0xffff) as usize;
                        let Some((index, c6_sim::state::UnitInstance::Unit(found))) = self
                            .sim
                            .state()
                            .players()
                            .get(actor)
                            .and_then(|p| p.next_unit_instance(slot))
                        else {
                            return Err("missing formation partner".into());
                        };
                        if index != slot || self.units.values().any(|&unit| unit == found) {
                            return Err(format!(
                                "unexpected formation partner at {actor:?}/{partner}"
                            )
                            .into());
                        }
                        self.units.insert((actor, partner), found);
                    }
                }
                self.displaced_moves.remove(&id);
                // Homeland names bands directly. The recording includes the
                // name draws but omits the localized string.
                if a["type_key"] == "UNITOPERATION_TOURISM_BOMB"
                    && self.sim.state().unit_name(id).is_none()
                {
                    self.issue(
                        actor,
                        Command::Culture(c6_sim::CultureOrder::NameBand {
                            unit: id,
                            name: format!("Band {}", a["unit"]),
                        }),
                    )?;
                }
                let order =
                    orders::unit(&self.sim, &self.units, id, a).ok_or("unsupported unit order")?;
                // Tactical still visits delayed roster slots, including a
                // reinforcement consumed by FormCorps. With moves left the
                // invalid operation is removed immediately. An exhausted unit
                // retains it until cleanup. Neither starts moving.
                let before = &a["before"];
                if name == "unit_operation"
                    && a["type_key"] == "UNITOPERATION_MOVE_TO"
                    && before["x"] == -9999
                    && before["y"] == -9999
                    && a["handler"] == 19
                    && a["append"] == 0
                {
                    if self.sim.state().units().get(id).is_some() {
                        self.check(id, &serde_json::from_value(before.clone())?)?;
                    } else {
                        self.check_delayed(
                            actor,
                            number(before, "id")?,
                            before,
                            a["unit_key"].as_str().ok_or("unit key")?,
                        )?;
                    }
                    let inherited = self.departed_moves.remove(&id);
                    let replacing = self.delayed_moves.remove(&id) || inherited;
                    if before["queue"] != usize::from(replacing)
                        || before["front"] != if replacing { 19 } else { -1 }
                    {
                        return Err("unexpected prior order on a delayed unit".into());
                    }
                    let mut expected = before.clone();
                    if inherited {
                        expected["activity"] = json!("6b25012e");
                    }
                    if number(before, "moves")? == 0 {
                        self.delayed_moves.insert(id);
                        expected["queue"] = json!(1);
                        expected["front"] = json!(19);
                    } else {
                        expected["queue"] = json!(0);
                        expected["front"] = json!(-1);
                    }
                    self.pending = Some((event, Subject::DelayedMove(expected)));
                    return Ok(());
                }
                let request = if name == "unit_operation" {
                    let started = self
                        .sim
                        .submit_operation(actor, order)
                        .map_err(|e| format!("{e:?}"))?;
                    Some((i64::from(number(a, "handler")?), started))
                } else {
                    // The controller may clear the old roster slot before cleanup.
                    // The successor never inherits this move.
                    let departing = match &order {
                        Command::Unit(c6_sim::UnitOrder::MergeUnits { reinforcement, .. }) => {
                            Some(*reinforcement)
                        }
                        _ if a["type_key"] == "UNITCOMMAND_UPGRADE" => Some(id),
                        _ => None,
                    };
                    if let Some(unit) = departing
                        && self.sim.state().units().get(unit).is_some_and(|u| {
                            matches!(
                                u.orders.kind(),
                                Some(c6_sim::state::UnitOperation::MoveTo { .. })
                            )
                        })
                    {
                        self.departed_moves.insert(unit);
                    }
                    self.issue(actor, order)?;
                    None
                };
                self.pending = Some((event, Subject::Unit(id, request)));
                Ok(())
            }
            "city_operation" | "city_command"
                if a["type_key"] == "CITYOPERATION_BUILD"
                    || a["type_key"] == "CITYCOMMAND_PURCHASE" =>
            {
                let city = self.city(actor, number(a, "city")?)?;
                let name = a["parameters"]["item"].as_str().ok_or("unknown build")?;
                let r = self.sim.rules();
                let item = if name.starts_with("UNIT_") {
                    use c6_rules::MilitaryFormation::{Army, Corps};
                    let kind = r
                        .units
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                        .ok_or("unit")?
                        .kind;
                    match a["parameters"]["formation"].as_i64() {
                        None | Some(-1 | 0) => ProductionItem::Unit(kind),
                        Some(1) => ProductionItem::Formation { kind, rank: Corps },
                        Some(2) => ProductionItem::Formation { kind, rank: Army },
                        _ => return Err("invalid unit formation".into()),
                    }
                } else if name.starts_with("PROJECT_") {
                    ProductionItem::Project(
                        r.projects
                            .iter()
                            .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                            .ok_or_else(|| format!("unknown project {name}"))?
                            .kind,
                    )
                } else if let Some(wonder) = r.wonders.iter().find(|w| {
                    w.key.eq_ignore_ascii_case(key(name)) && name.starts_with("BUILDING_")
                }) {
                    let p = &a["parameters"];
                    let plot = if p["x"] == -9999 && p["y"] == -9999 {
                        None
                    } else {
                        Some(coordinate(number(p, "x")?, number(p, "y")?)?)
                    };
                    if a["type_key"] == "CITYOPERATION_BUILD" {
                        // The proposed plot need not be the existing construction site.
                        let request = c6_sim::state::ConstructionRequest::Wonder {
                            kind: wonder.kind,
                            plot,
                        };
                        return self.issue(
                            actor,
                            Command::City(CityOrder::Construct {
                                city,
                                request,
                                placement: QueuePlacement::Exclusive,
                            }),
                        );
                    }
                    ProductionItem::Wonder {
                        kind: wonder.kind,
                        plot: plot.ok_or("missing purchase plot")?,
                    }
                } else if name.starts_with("DISTRICT_") {
                    let district = r
                        .districts
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                        .ok_or("unknown district")?;
                    let plot = crate::plot(&a["parameters"]);
                    let s = self.sim.state();
                    if let Some(id) = s.board().district(plot)
                        && let Some(d) = s.districts().get(id)
                        && d.city == city
                        && d.kind == district.kind
                        && d.pillaged
                    {
                        ProductionItem::RepairDistrict(id)
                    } else {
                        ProductionItem::District {
                            kind: district.kind,
                            plot,
                        }
                    }
                } else {
                    let b = r
                        .buildings
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                        .ok_or_else(|| format!("unknown building {name}"))?;
                    if self
                        .sim
                        .state()
                        .cities()
                        .get(city)
                        .unwrap()
                        .pillaged_buildings
                        .contains(b.kind.index())
                    {
                        ProductionItem::RepairBuilding(b.kind)
                    } else {
                        ProductionItem::Building(b.kind)
                    }
                };
                let order = if a["type_key"] == "CITYCOMMAND_PURCHASE" {
                    use c6_sim::economy::Currency;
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
    let mut args = args.peekable();
    let mut trace = if args.peek().is_some_and(|a| a == "--trace-state") {
        args.next();
        Some(std::io::BufWriter::new(std::fs::File::create_new(
            args.next().ok_or("--trace-state FILE")?,
        )?))
    } else {
        None
    };
    let boundary = args
        .next()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(&path).join("boundaries.jsonl"));
    let mut saves = crate::rows::<Value>(&boundary)?;
    if saves.next().ok_or("missing boundary header")?? != header {
        return Err("wrong boundary header".into());
    }
    let mut checkpoint = |seen: &Value| -> Result<Frame> {
        let f: Frame = serde_json::from_value(saves.next().ok_or("missing boundary")??)?;
        if seen["event_index"] != f.event_index || seen["file"] != f.file {
            return Err("wrong save".into());
        }
        Ok(f)
    };
    let first = checkpoint(&start)?;
    let mut sim = opening::load(&header, &start)?;
    opening::research(&mut sim, &first)?;
    let mut run = Run {
        sim,
        units: HashMap::new(),
        cities: HashMap::new(),
        works: HashMap::new(),
        pending: None,
        delayed_moves: BTreeSet::new(),
        departed_moves: BTreeSet::new(),
        displaced_moves: BTreeSet::new(),
        schedule: Default::default(),
        spies: HashMap::new(),
        controller: Recorded::new(rows),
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
    run.extra(&first)?;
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
        let result = run.step(&a);
        if let Some(out) = trace.as_mut()
            && a["kind"] == "phase"
            && a["name"] == "activate"
            && result.is_ok()
            && let Some(map) = run.sim.state().initial_danger()
        {
            let risk: Vec<_> = map.iter().enumerate().filter(|(_, v)| **v != 0).collect();
            writeln!(
                out,
                "{}",
                json!({"turn":a["turn"],"event":a["event_index"],"owner":a["owner"],"risk":risk})
            )?;
        }
        if let Err(e) = run.controller.check().and(result).and_then(|()| {
            if a["kind"] == "frame" {
                let f = checkpoint(&a)?;
                if let Some(out) = trace.as_mut() {
                    let state = run.sim.state();
                    let balances: Vec<_> = state.players().iter().take(6).map(|(_, p)| {
                        use c6_sim::state::income::TICK;
                        (p.gold_precise() / TICK, p.faith_precise() / TICK)
                    }).collect();
                    let ages: Vec<_> = state
                        .players()
                        .iter()
                        .take(6)
                        .map(|(_, p)| {
                            let age = p.ages.age;
                            let flag = i8::from(age.is_golden()) - i8::from(age == c6_rules::Age::Dark);
                            (flag, p.ages.era_score)
                        })
                        .collect();
                    let workers: Vec<_> = state
                        .cities()
                        .iter()
                        .map(|(_, c)| {
                            (
                                c.plot.index(),
                                c.worked_plots.iter().map(|p| p.index()).collect::<Vec<_>>(),
                            )
                        })
                        .collect();
                    let shores: Vec<_> = f
                        .units
                        .iter()
                        .filter_map(|u| {
                            let id = run.units.get(&(seat(u.owner), u.id))?;
                            let unit = state.units().get(*id)?;
                            Some((
                                u.owner,
                                u.id,
                                c6_sim::modifiers::has_ability(
                                    state,
                                    unit,
                                    c6_rules::RuleFlag::IgnoreShores,
                                ),
                            ))
                        })
                        .collect();
                    writeln!(
                        out,
                        "{}",
                        json!({"file":f.file,"workers":workers,"shores":shores,"ages":ages,"balances":balances})
                    )?;
                }
                run.extra(&f)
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
