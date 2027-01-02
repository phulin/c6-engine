//! Stop at the first disagreement. Later inputs never overwrite simulated state.
use super::controller::{Recorded, civic, policy_command};
use super::*;
use crate::{
    archive::{ArchivedCheckpoint as Checkpoint, ArchivedUnit as SampleUnit},
    opening,
};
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
    DelayedMove(UnitId, Command, crate::archive::Unit),
    NestedUnit(UnitId),
    OpeningRebase(UnitId, u8),
    ReturnedLevy(String),
    Spy(spies::Call),
}

struct Run {
    schedule: c6_ai::npc::schedule::Schedule,
    running_raids: Option<Vec<c6_ai::npc::schedule::Job>>,
    spies: HashMap<(PlayerId, u32), u16>,
    sim: Simulator,
    units: Units,
    cities: HashMap<(PlayerId, u32), CityId>,
    works: HashMap<u32, WorkIdentity>,
    controller: Arc<Recorded>,
    pending: Option<(u64, Subject)>,
    delayed_orders: HashMap<UnitId, i32>,
    reinforcements: HashMap<UnitId, GameState>,
    displaced_orders: HashMap<UnitId, &'static str>,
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
        // A player can acquire several cities before the next save.
        // Match the owner-local allocation serial and recycled slot.
        let owner = self
            .sim
            .state()
            .players()
            .get(actor)
            .ok_or("missing owner")?;
        let handle = ((local >> 16) as u16, (local & 0xffff) as usize);
        let id = owner
            .cities
            .iter()
            .copied()
            .find(|&id| owner.local_city_id(id) == Some(handle))
            .ok_or_else(|| format!("missing city {actor:?}/{local}"))?;
        self.cities.insert((actor, local), id);
        Ok(id)
    }

    fn sample(&mut self, b: &SampleUnit, kind: &str) -> Result<UnitId> {
        let actor = seat(b.owner);
        let local = b.id;
        let id = self.bind_unit(actor, local, b, kind)?;
        self.check(id, b, b.values())?;
        Ok(id)
    }

    fn bind_unit(
        &mut self,
        actor: PlayerId,
        local: u32,
        b: &SampleUnit,
        kind: &str,
    ) -> Result<UnitId> {
        let s = self.sim.state();
        let id = match self.units.get(&(actor, local)) {
            Some(&id) => id,
            None => {
                let matches = s.units().iter().filter(|(id, u)| {
                    u.owner == actor
                        && u.plot == c6_core::PlotId::new((b.x + 74 * b.y) as u32)
                        && s.rules().unit(u.kind).key.eq_ignore_ascii_case(key(kind))
                        && !self.units.values().any(|bound| bound == id)
                });
                let mut candidates = matches.map(|(id, _)| id);
                let first = candidates.next().ok_or_else(|| {
                    format!(
                        "no {kind} for {actor:?}/{local} at {}, unbound {:?}",
                        c6_core::PlotId::new((b.x + 74 * b.y) as u32).index(),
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
    fn check_delayed(
        &self,
        owner: PlayerId,
        local: u32,
        unit: &SampleUnit,
        name: &str,
    ) -> Result<()> {
        let state = self.sim.state();
        let (kind, hp) = state
            .players()
            .get(owner)
            .and_then(|p| p.delayed_unit_at((local & 0xffff) as usize))
            .ok_or_else(|| format!("missing delayed unit {owner:?}/{local} {name}"))?;
        if unit.damage != 100 - hp.max(0)
            || !state.rules().unit(kind).key.eq_ignore_ascii_case(key(name))
        {
            return Err(format!("unexpected delayed unit {kind:?} with {hp} HP").into());
        }
        Ok(())
    }

    fn check(&self, id: UnitId, row: &SampleUnit, want: Values) -> Result<()> {
        let got = actual(self.sim.state().units().get(id));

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

    fn cursor(&self, a: &Event) -> Result<()> {
        let cursor = self.sim.state().rng().gameplay;
        if let Some(expected) = a.calls.as_ref().copied().map(u64::from)
            // The enclosing operation has completed before a nested
            // result is read. Later rolls are checked at their own rows.
            && (u64::from(cursor.call_count()) < expected
                || u64::from(cursor.call_count()) > expected
                    && !matches!(self.pending, Some((_, Subject::NestedUnit(_) | Subject::ReturnedLevy(_) | Subject::OpeningRebase(..)))))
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
    // Windows reports the expelled unit's cancellation separately, after
    // the diplomatic action has already relocated it and cleared the order.
    fn issue_with_expulsions(&mut self, actor: PlayerId, command: Command) -> Result<()> {
        use c6_sim::state::UnitOperation::*;
        let orders: Vec<_> = self
            .sim
            .state()
            .units()
            .iter()
            .filter(|(_, u)| u.owner == actor)
            .filter_map(|(id, u)| {
                let clear = match u.orders.kind()? {
                    MoveTo { .. } => "cancel_move",
                    Fortify => "cancel_fortify",
                    Swap { .. } => "cancel_swap",
                    Improve { .. } => "cancel_build_improvement",
                    _ => return None,
                };
                let borrowed = self
                    .sim
                    .state()
                    .diplomacy()
                    .levies()
                    .iter()
                    .any(|l| l.commander == actor && l.units.contains(&id));
                Some((id, u.plot, clear, borrowed))
            })
            .collect();
        self.issue(actor, command)?;
        self.displaced_orders.extend(orders.into_iter().filter_map(
            |(id, from, clear, borrowed)| {
                // A returned levy is recreated under the provider's handle.
                let cleared = match self.sim.state().units().get(id) {
                    Some(u) => u.plot != from && !u.has_pending_operation(),
                    None => borrowed,
                };
                cleared.then_some((id, clear))
            },
        ));
        Ok(())
    }

    fn end(&mut self, actor: PlayerId) -> Result<()> {
        if actor == seat(63) {
            self.finish_raids(actor);
        }
        self.displaced_orders.clear();
        // A delayed unit can retain an unstarted order until the roster
        // is swept. No cancel request is required (59, 1908923).
        self.delayed_orders.clear();
        self.reinforcements.clear();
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

    fn boundary(&mut self, f: &Checkpoint) -> Result<()> {
        let a = &f.roster;
        if !f.terminal
            && let Some(id) = a.selected.as_ref().copied()
            && (self.sim.state().phase() != Phase::Starting
                || self.sim.state().active_player() != seat(id))
        {
            return Err("wrong player handoff".into());
        }
        let rng = self.sim.state().rng().gameplay;
        let cursor = [rng.seed(), rng.call_count()];
        if a.random != cursor {
            return Err(format!("RNG expected {:?}, got {cursor:?}", a.random).into());
        }
        let units = &a.units;
        self.spies.retain(|&(p, local), _| {
            units
                .iter()
                .any(|u| u.unit_key == "UNIT_SPY" && u.id == local && seat(u.owner) == p)
        });
        let mut roster = BTreeSet::new();
        let mut dead = 0;
        let mut off_map = 0;
        for u in units.iter() {
            // Dead and expended units can remain in a save until roster cleanup.
            // A levy can return and be removed during the same city capture.
            // A defeated owner has no live roster to bind it against.
            if u.x == -9999 && u.y == -9999 && u.unit_key != "UNIT_SPY" {
                let handle = (seat(u.owner), u.id);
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
                    let name = u.unit_key.as_str();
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
                    self.check(id, u, u.values())?;
                    continue;
                }
                if u.damage != 100
                    && !self.units.contains_key(&handle)
                    && !self
                        .sim
                        .state()
                        .players()
                        .get(handle.0)
                        .is_some_and(|p| !p.alive)
                {
                    self.check_delayed(handle.0, handle.1, u, u.unit_key.as_str())?;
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
            if u.unit_key == "UNIT_SPY" {
                if u.x == -9999 && u.y == -9999 {
                    let owner = seat(u.owner);
                    let local = u.id;
                    if self
                        .sim
                        .state()
                        .players()
                        .get(owner)
                        .is_some_and(|p| !p.alive)
                        || self
                            .spies
                            .get(&(owner, local))
                            .is_some_and(|&slot| self.agent(owner, slot).is_none())
                    {
                        // The mission killed the agent. Its off-map unit
                        // survives in the old slot until end-turn cleanup.
                        self.spies.remove(&(owner, local));
                        dead += 1;
                        continue;
                    }
                }
                let slot = self.bind_spy(u)?;
                // Travel leaves the departing unit in this roster until
                // cleanup. Even a one-turn trip returns with a new unit ID.
                if !self.agent(seat(u.owner), slot).unwrap().on_map() {
                    off_map += 1;
                }
            } else {
                let id = self.sample(u, u.unit_key.as_str())?;
                if !roster.insert(id) {
                    return Err(format!("duplicate native binding for {id:?}").into());
                }
            }
        }
        let s = self.sim.state();
        let mut expected = BTreeMap::new();
        for camp in a.camps.iter() {
            let p = coordinate(camp.x, camp.y)?;
            expected.insert(
                p.index(),
                camp.requests.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
            );
        }
        let mut actual = BTreeMap::new();
        for t in s.tribes().iter().filter(|t| t.alive && t.needed != [0; 4]) {
            let (_, tags) = t.recruitment(s.game_speed());
            let needed: Vec<_> = tags
                .into_iter()
                .zip(t.needed)
                .flat_map(|(tag, n)| std::iter::repeat_n(crate::recruit::native_tag(tag), n.into()))
                .collect();
            actual.insert(t.camp.index(), needed);
        }
        if actual != expected {
            return Err(format!(
                "camp requests expected {} got {}",
                json!(expected),
                json!(actual)
            )
            .into());
        }
        for (slot, queue) in a.civic_queues.iter().enumerate() {
            let actor = seat(if slot >= 15 {
                slot as u32 + 47
            } else {
                slot as u32
            });
            let native: Vec<_> = queue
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
        if a.unit_count as usize != n + dead || units.len() != n + dead {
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
            return Err(format!("expected {} roster entries, got {} including {dead} pending removals, extra units {extra:?}",a.unit_count as usize,n+dead).into());
        }
        let cities = &a.cities;
        for row @ &(x, y, raw, pop, native) in cities.iter() {
            let pos = coordinate(x, y)?;
            let (id, c) = s
                .cities()
                .iter()
                .find(|(_, c)| c.plot == pos)
                .ok_or_else(|| format!("missing city {row:?}"))?;
            if c.owner != seat(raw)
                || c.population != pop
                || self
                    .cities
                    .insert((seat(raw), native), id)
                    .is_some_and(|old| old != id)
            {
                return Err(format!(
                    "city {row:?} has owner {:?} population {}",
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
    fn extra(&self, f: &Checkpoint) -> Result<()> {
        let s = self.sim.state();
        for (owner, (titles, posts)) in f.governors.iter().enumerate() {
            let spent = posts.iter().map(|post| post.2.len()).sum::<usize>();
            let actual = s.players().get(seat(owner as u32)).unwrap().governor_titles;
            if spent + usize::from(actual) != usize::from(*titles) {
                return Err(format!("seat {owner} governor titles: {titles} granted, {spent} spent, got {actual} available").into());
            }
        }
        for sample in f.units.iter() {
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
                .map(|i| s.rules().promotions[i].key.as_str())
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
        for (raw, city, item, q8) in f.production.iter() {
            balances.insert(
                (*raw, *city, key(item).to_ascii_lowercase()),
                i64::from(*q8) * 25,
            );
        }
        for &(_, _, raw, _, native, ..) in f.cities.iter() {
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
                        "production {raw}/{native} {item:?} expected {expected}/6400 got {got}/6400"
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
    fn deal(&mut self, actor: PlayerId, row: &Event) -> Result<()> {
        use c6_sim::diplomacy::deals::{DURATION, Order};
        use c6_sim::state::diplomacy::{CitySettlement, CityTerm, Exchange::*, Terms};
        // Either participant can be taking its turn when negotiations
        // conclude. Items encode the actual transfer directions.
        let target = seat(row.target.ok_or("missing target")?.try_into()?);
        let (actor, target) = if self.sim.state().active_player() == target {
            (target, actor)
        } else {
            (actor, target)
        };
        let mut terms = Terms::default();
        let mut joint_signers = [false; 2];
        let mut allies = [false; 2];
        for item in row
            .operation()?
            .items
            .as_deref()
            .ok_or("missing working deal")?
        {
            let from = seat(item.from);
            let to = seat(item.to);
            let give = from == actor && to == target;
            let payment = if give {
                &mut terms.give
            } else if from == target && to == actor {
                &mut terms.request
            } else {
                return Err(format!("unexpected deal direction {from:?} to {to:?}").into());
            };
            let direction = |out, incoming| if give { out } else { incoming };
            let duration = item.duration;
            terms.exchange_order.push(
                match (item.r#type.as_str(), item.subtype.as_str(), duration) {
                    ("05eb0df7", _, 0) => {
                        payment.gold = item.amount.ok_or("missing amount")?.try_into()?;
                        direction(GiveGold, RequestGold)
                    }
                    ("05eb0df7", _, DURATION) => {
                        payment.gold_per_turn = item.amount.ok_or("missing amount")?.try_into()?;
                        direction(GiveGoldPerTurn, RequestGoldPerTurn)
                    }
                    ("d384eeb7", subtype, 0) => {
                        let Some([0x234988cf, 3, 0, 0, local]) =
                            orders::wire_words(&item.parameters)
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
                    ("9cadb110", _, 0) => {
                        // Captive identifies a prisoner by the original owner's
                        // citizen name index, independent of unit or spy slots.
                        let Some([0x234988cf, 2, 0, 0, name]) =
                            orders::wire_words(&item.parameters)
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
                    ("7b595c2d", _, 0) => {
                        // GreatWork::GetValueType is the global work index,
                        // bound at creation, independent of its current venue.
                        let Some([0x234988cf, 2, 0, 0, id]) = orders::wire_words(&item.parameters)
                        else {
                            return Err("invalid Great Work deal parameters".into());
                        };
                        payment
                            .works
                            .push(*self.works.get(&id).ok_or("unbound Great Work in deal")?);
                        direction(GiveWork, RequestWork)
                    }
                    ("89431d84", _, 0) => {
                        payment.favor = item.amount.ok_or("missing amount")?.try_into()?;
                        direction(GiveFavor, RequestFavor)
                    }
                    ("c03f9783", _, 0 | DURATION) => {
                        let r = self
                            .sim
                            .rules()
                            .resources
                            .iter()
                            .find(|r| item.resource.as_deref() == Some(r.key.as_str()))
                            .ok_or("unknown resource")?;
                        payment
                            .resources
                            .push((r.kind, item.amount.ok_or("missing amount")?.try_into()?));
                        direction(GiveResource, RequestResource)
                    }
                    // The two treaty items end the war once, before
                    // the exchange of payments, regardless of item order.
                    ("00000000", "209afa81", 10) => {
                        terms.peace.get_or_insert_default();
                        continue;
                    }
                    ("00000000", "6932036b", DURATION) => {
                        use c6_rules::Alliance as Kind;
                        let Some([0x234988cf, 2, 0, 0, index]) =
                            orders::wire_words(&item.parameters)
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
                    ("00000000", "236dda8a", DURATION) => {
                        use c6_sim::state::diplomacy::{WarAgreement, WarCause};
                        let Some([0x234988cf, 2, 0, 0, opponent]) =
                            orders::wire_words(&item.parameters)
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
                    ("00000000", "f18dfd9a", DURATION) => {
                        payment.open_borders = true;
                        direction(GiveOpenBorders, RequestOpenBorders)
                    }
                    _ => return Err(format!("unsupported deal item {item:?}").into()),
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

    fn draw(&mut self, a: &crate::archive::ArchivedDraw) -> Result<()> {
        let seed = a.seed;
        let count = a.draw;
        let cursor = self.sim.state().rng().gameplay;
        // Gameplay rolls belong to the enclosing command. The controller
        // owns only its own tie breaks, never a roll nested in game logic.
        if a.source == "controller" {
            if (cursor.seed(), cursor.call_count()) != (seed, count) {
                return Err(format!("controller draw {seed}/{count} at {cursor:?}").into());
            }
            self.sim.world_mut().draw_gameplay(a.bound);
        } else if a.source != "gameplay" {
            return Err("unknown draw source".into());
        } else if cursor.call_count() <= count {
            return Err(format!("missing gameplay draw {} at {count}", a.purpose).into());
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
    fn bind_work(&mut self, a: &Event, work: &crate::archive::ArchivedWork) -> Result<()> {
        let plot = coordinate(work.x, work.y)?;
        let (_, city) = self
            .sim
            .state()
            .city_at_plot(plot)
            .ok_or("missing Great Work city")?;
        let venue = self.venue(work.building)?;
        let owner = seat(a.owner.ok_or("missing owner")?);
        let creator = work.creator;
        let id = work.work;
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

    fn move_work(&mut self, actor: PlayerId, a: &Event) -> Result<()> {
        if a.field(0x0483191c) != a.owner.as_ref().copied().map(i64::from) {
            return Err("unexpected Great Work owner".into());
        }
        // A newly independent city can move its inherited works before
        // its first save boundary (Windows 56, 1860222).
        let src = self.city(
            actor,
            a.field(0x262cb79e).ok_or("missing 262cb79e")?.try_into()?,
        )?;
        let venue = self.venue(a.field(0x84dbad68).ok_or("missing 84dbad68")?.try_into()?)?;
        let identity = *self
            .works
            .get(&a.field(0xdc6e26b0).ok_or("missing dc6e26b0")?.try_into()?)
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
        let moved = u64::from(a.operation()?.processed_at.ok_or("missing processed_at")?)
            > a.event_index + 1;
        let from = match (work, moved) {
            (None, false) => return Ok(()),
            (Some(work), true) if work.slot.venue == venue => work.slot,
            _ => return Err("Great Work source disagrees with Windows move".into()),
        };
        let to = Slot {
            city: self.city(
                actor,
                a.field(0xe5f2cf9b).ok_or("missing e5f2cf9b")?.try_into()?,
            )?,
            venue: self.venue(a.field(0xb18e6fa8).ok_or("missing b18e6fa8")?.try_into()?)?,
            index: a.field(0x2baddf94).ok_or("missing 2baddf94")?.try_into()?,
        };
        self.issue(
            actor,
            Command::GreatWork(c6_sim::progression::works::Order::Move { from, to }),
        )
    }

    fn step(&mut self, a: &Event) -> Result<()> {
        if self.running_raids.is_some()
            && (matches!(a.kind, Kind::Phase) && a.name.as_deref() == Some("deactivate")
                || matches!(a.kind, Kind::Action(_)) && !a.callers.iter().any(|pc| pc == "5400e8"))
        {
            self.close_raid_pass()?;
        }
        if a.scope.is_some() && super::controller::is_input(a) {
            return Err(format!(
                "missing callback {} for native seat {} ({}, scope {})",
                a.name.as_deref().unwrap_or_default(),
                a.owner.ok_or("missing owner")?,
                a.key.as_deref().or(a.civic.as_deref()).unwrap_or_default(),
                a.scope.unwrap()
            )
            .into());
        }
        if matches!(a.kind, Kind::Selection) && a.name.as_deref() == Some("agenda") {
            let actor = seat(a.owner.ok_or("missing agenda owner")?);
            let expected = opening::agenda(a.key.as_deref().ok_or("missing agenda")?)?;
            let actual = self
                .sim
                .state()
                .players()
                .get(actor)
                .and_then(|p| p.civic_agenda);
            if actual != Some(expected) {
                return Err(
                    format!("agenda {actor:?} expected {expected:?}, got {actual:?}").into(),
                );
            }
            return Ok(());
        }
        if let Kind::Grant { titles } = a.kind {
            // The command or activation has already awarded these titles.
            let actor = seat(a.owner.ok_or("missing owner")?);
            let available = self
                .sim
                .state()
                .players()
                .get(actor)
                .ok_or("missing grant recipient")?
                .governor_titles;
            if u32::from(available) < titles {
                return Err(format!("missing governor title grant for {actor:?}").into());
            }
            return Ok(());
        }
        if let Kind::WorkCreated(work) = &a.kind {
            return self.bind_work(a, work);
        }
        if let Kind::Congress { ballots } = &a.kind {
            return self.congress(a.turn, ballots);
        }
        if let Kind::Draw(draw) = &a.kind {
            return self.draw(draw);
        }

        if matches!(a.kind, Kind::Phase) {
            let actor = seat(a.owner.ok_or("missing owner")?);
            let name = a.name.as_deref().ok_or("missing phase")?;
            if name == "closed" {
                return Ok(());
            }
            if self.sim.state().active_player() != actor || a.turn != self.sim.state().turn() {
                return Err(format!(
                    "expected {actor:?} on {}, got {:?} on {}",
                    a.turn,
                    self.sim.state().active_player(),
                    self.sim.state().turn()
                )
                .into());
            }
            return match name {
                "selected"
                    if matches!(self.sim.state().phase(), Phase::Starting | Phase::Finished) =>
                {
                    Ok(())
                }
                "activate" => {
                    // A terminal checkpoint can still contain the same departed
                    // spy as the previous save. Retire its handle before arrivals.
                    let agents = &self
                        .sim
                        .state()
                        .players()
                        .get(actor)
                        .unwrap()
                        .espionage
                        .spies;
                    self.spies.retain(|&(p, _), slot| {
                        p != actor
                            || agents
                                .get(usize::from(*slot))
                                .is_some_and(|a| a.is_some_and(|s| s.on_map()))
                    });
                    self.sim
                        .activate_selected()
                        .map_err(|e| format!("{e:?}").into())
                }
                "controller" if actor == seat(63) => self.raids(actor),
                "controller" | "ready" => Ok(()),
                "deactivate" => self.end(actor),
                _ => Err(format!("unexpected phase {name}").into()),
            };
        }
        if let Some(kind) = crate::governors::kind(a) {
            use crate::governors::Call;
            let actor = seat(a.owner.ok_or("missing owner")?);
            let s = self.sim.state();
            if actor != s.active_player() || a.turn != s.turn() {
                return Err("governor decision outside player turn".into());
            }
            let (governor, call) = crate::governors::resolve(&self.sim, &self.cities, kind, a)?;
            match call {
                Call::Issue(order) => {
                    self.issue_with_expulsions(actor, Command::Progression(order))?
                }
                Call::Check(field, expected, actual) if actual != expected => {
                    return Err(
                        format!("{governor:?} {field} expected {expected}, got {actual}").into(),
                    );
                }
                Call::UnknownCity => return Err("unknown governor post".into()),
                Call::Check(..) | Call::Ignored => (),
            }
            if a.name.as_deref() == Some("player_operation")
                && a.operation()?.processed_at.is_none()
            {
                return Err("missing governor execution report".into());
            }
            return Ok(());
        }
        // Annexation and conquest remove visiting governors in player order.
        // A temporary patron can declare war inside the same command.
        // At the command boundary the defeated city-state must be at peace.
        if (a.name.as_deref() == Some("declare_war") && a.arg == Some(1348783716)
            || super::controller::automatic_peace(a))
            && let Some(parent) = self.controller.parent(a)
            && matches!(
                parent.type_key.as_deref(),
                Some("UNITCOMMAND_ACTIVATE_GREAT_PERSON" | "UNITOPERATION_MOVE_TO")
            )
        {
            let state = self.sim.state();
            for raw in [
                a.owner.ok_or("missing owner")?,
                a.choice.ok_or("missing target")?.try_into()?,
            ] {
                let id = seat(raw);
                if state.players().get(id).is_some_and(|p| {
                    p.kind == c6_sim::state::PlayerKind::CityState
                        && !p.alive
                        && p.cities.is_empty()
                }) && state.suzerain(id).is_none()
                {
                    if !state.diplomacy().war_mask(id).is_empty() {
                        return Err(format!("defeated {id:?} retained a war").into());
                    }
                    return Ok(());
                }
            }
        }
        // These are nested consequences of a declaration or envoy change.
        // DeclareWarOn is recorded before CanDeclareWarOn runs.
        if a.name.as_deref() == Some("declare_war") {
            let actor = seat(a.owner.ok_or("missing owner")?);
            let s = self.sim.state();
            use c6_sim::state::diplomacy::WarCause::*;
            let target = seat(a.choice.ok_or("missing choice")?.try_into()?);
            let cause = match a.arg.as_ref().copied().ok_or("missing declaration cause")? as i32 {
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
            let actor = seat(a.owner.ok_or("missing owner")?);
            let target = seat(a.choice.ok_or("missing choice")?.try_into()?);
            let state = self.sim.state();
            // UpdateSuzerain attempts peace with every hostile minor.
            // CanMakePeaceWith rejects the call while its patron is an enemy.
            let veto = a.flag == Some(0)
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
        if a.name.as_deref() == Some("finish_moves")
            && a.callers.get(1).is_some_and(|site| site == "2ed308")
        {
            let kind = a.unit_key.as_deref().ok_or("missing levy unit type")?;
            if self.pending.is_some() {
                return Err("overlapping levy return".into());
            }
            self.pending = Some((a.event_index, Subject::ReturnedLevy(kind.to_owned())));
            return Ok(());
        }
        // An AI claim is paid automatically when its points cross the
        // threshold during activation. Validate the resulting recruitment.
        if matches!(a.kind, Kind::Effect(_)) {
            let actor = seat(a.owner.ok_or("missing owner")?);
            if matches!(a.name.as_deref(), Some("delegation" | "embassy")) {
                let host = seat(a.choice.ok_or("missing choice")?.try_into()?);
                let mission = if a.name.as_deref() == Some("delegation") {
                    DiplomaticMission::Delegation
                } else {
                    DiplomaticMission::Embassy
                };
                let actual = self.sim.state().diplomacy().get(actor, host).representation;
                let present = actual == Representation::Present(mission);
                if a.flag != Some(i32::from(present)) {
                    return Err(format!(
                        "mission {actor:?} to {host:?} flag {}, got {actual:?}",
                        a.flag.ok_or("missing flag")?
                    )
                    .into());
                }
                return Ok(());
            }
            if a.name.as_deref() == Some("recruit_person") {
                let id: u32 = a.choice.ok_or("missing choice")?.try_into()?;
                if self.sim.state().great_people().past.iter().any(|p| {
                    u32::from(p.person.0) == id
                        && p.recipient.is_some_and(|(owner, _)| owner == actor)
                }) {
                    return Ok(());
                }
                return Err(format!("missing recruitment {id} by {actor:?}").into());
            }
            // Automatic movement exhaustion already ran in the enclosing phase.
            if a.name.as_deref() != Some("finish_moves") {
                return Err(
                    format!("unknown effect {}", a.name.as_deref().unwrap_or_default()).into(),
                );
            }
            if a.unit_key.as_deref() == Some("UNIT_SPY") {
                return self.spy_call(actor, a);
            }
            // Newly recruited partisans first appear here. The enclosing
            // operation already spent their moves, so check the result row.
            let id = self.bind_unit(
                actor,
                a.unit.ok_or("missing unit")?,
                a.before()?,
                a.unit_key.as_deref().ok_or("missing automatic unit kind")?,
            )?;
            if self
                .pending
                .replace((
                    a.event_index,
                    if a.phase.as_deref() == Some("opening")
                        && a.callers.get(2).is_some_and(|v| v == "379a5e")
                    {
                        Subject::OpeningRebase(id, a.before()?.attacks)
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
            let actor = seat(a.owner.ok_or("missing owner")?);
            let id = *self
                .units
                .get(&(actor, a.unit.ok_or("missing unit")?))
                .ok_or("unbound recalled trader")?;
            if self.pending.is_some()
                || c6_sim::economy::trade::is_active_trader(self.sim.state(), id)
            {
                return Err("expected trader recall".into());
            }
            self.pending = Some((a.event_index, Subject::NestedUnit(id)));
            return Ok(());
        }
        if a.phase.as_deref() != Some("closing") && a.phase.as_deref() != Some("world") {
            self.cursor(a)?;
        }
        if let Kind::Result(outcome) = &a.kind {
            let (event, subject) = self.pending.take().ok_or("unexpected unit result")?;
            if outcome.action != event {
                return Err("mispaired result".into());
            }
            let (id, request) = match subject {
                Subject::NestedUnit(id) => (id, None),
                Subject::OpeningRebase(id, attacks) => {
                    // Disabled airfields evacuate before the opening movement refresh.
                    // Check the exhaustion and the refreshed budget independently.
                    let sample = outcome.sample()?;
                    let mut want = sample.values();
                    let state = self.sim.state();
                    if sample.attacks != attacks
                        || sample.moves != 0
                        || state.flight(id).is_none_or(|f| f.patrol.is_some())
                    {
                        return Err("invalid automatic rebase".into());
                    }
                    want[2] = i64::from(sample.max_attacks.ok_or("missing max attacks")?);
                    want[1] = i64::from(
                        c6_core::MovementPoints::from_whole(
                            sample.max_moves.ok_or("missing max moves")?,
                        )
                        .q8(),
                    );
                    return self.check(id, sample, want);
                }
                Subject::ReturnedLevy(kind) => {
                    return self.sample(outcome.sample()?, &kind).map(|_| ());
                }
                Subject::DelayedMove(id, order, mut expected) => {
                    let sample = outcome.sample()?;
                    if outcome.starts.as_deref() != Some(&[][..]) {
                        return Err("unexpected operation start on a delayed unit".into());
                    }
                    // A consumed reinforcement can still traverse its formation's
                    // cached path (74, 1083855). Verify that movement from its
                    // last live position without resurrecting it in the game.
                    if sample.x >= 0 {
                        let state = self
                            .reinforcements
                            .remove(&id)
                            .ok_or("no pre-merge formation")?;
                        let mut probe = Simulator::from_snapshot(state);
                        probe
                            .submit_operation(seat(expected.owner), order)
                            .map_err(|e| format!("{e:?}"))?;
                        let moved = probe
                            .state()
                            .units()
                            .get(id)
                            .ok_or("missing reinforcement")?;
                        if actual(Some(moved)) != sample.values() || moved.has_pending_operation() {
                            return Err(format!(
                                "delayed movement expected {:?}, got {:?}",
                                sample.values(),
                                actual(Some(moved))
                            )
                            .into());
                        }
                        expected.x = (moved.plot.index() % 74) as i32;
                        expected.y = (moved.plot.index() / 74) as i32;
                        expected.moves = moved.movement.q8();
                        expected.activity = "6b25012e".into();
                    }
                    if !sample.matches(&expected) {
                        return Err("unexpected delayed unit result".into());
                    }
                    return Ok(());
                }
                Subject::Spy(call) => return self.spy_return(call, outcome),
                Subject::Unit(id, request) => (id, request),
            };
            if let Some((handler, started)) = request {
                let starts = outcome.starts.as_deref().ok_or("missing operation trace")?;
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
                    if outcome.sample()?.queue != Some(u32::from(queued))
                        || outcome.sample()?.front != Some(front as i32)
                    {
                        return Err(format!(
                            "expected front {}, got {front}",
                            outcome.sample()?.front.ok_or("missing front")?
                        )
                        .into());
                    }
                }
            }
            if outcome.after.is_none() {
                return if self.sim.state().units().get(id).is_none() {
                    Ok(())
                } else {
                    Err("expected unit removal".into())
                };
            }
            return self.check(id, outcome.sample()?, outcome.sample()?.values());
        }
        if matches!(a.kind, Kind::Unlock) {
            let actor = seat(a.owner.ok_or("missing owner")?);
            let player = self.sim.state().players().get(actor).unwrap();
            let r = self.sim.rules();
            let name = key(a.type_key.as_deref().ok_or("missing discovery")?);
            let got = if a.name.as_deref() == Some("civic_completed") {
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
            a.kind,
            Kind::Action(_) | Kind::Selection | Kind::Input | Kind::Clear
        ) {
            return Err(format!("unhandled {:?}", a.kind).into());
        }
        let actor = seat(a.owner.ok_or("missing owner")?);
        let s = self.sim.state();
        let name = a.name.as_deref().ok_or("no name")?;
        let player = s.players().get(actor).ok_or("missing player")?;
        let active = s.active_player();
        let recipient_turn = name == "deal"
            && seat(a.target.ok_or("missing target")?.try_into()?) == active
            || name == "friendship"
                && seat(a.choice.ok_or("missing choice")?.try_into()?) == active;
        if (actor != active && !recipient_turn) || a.turn != s.turn() {
            return Err(format!(
                "expected {:?} on {}, got {:?} on {}",
                actor,
                a.turn,
                s.active_player(),
                s.turn()
            )
            .into());
        }
        // Progress notifications must never select or replace research.
        if matches!(a.kind, Kind::Selection) {
            let civic = civic(s, a.key.as_deref().ok_or("missing key")?)?;
            return if player.current_civic == Some(civic)
                || player.civic_progress_precise(civic.index()) > 0
                || player.has_civic(civic)
            {
                Ok(())
            } else {
                Err(format!(
                    "unexpected civic progress {}",
                    a.key.as_deref().unwrap_or_default()
                )
                .into())
            };
        }
        match name {
            "cancel_move" | "cancel_fortify" | "cancel_swap" | "cancel_build_improvement" => {
                let unit = *self
                    .units
                    .get(&(actor, a.unit.ok_or("missing unit")?))
                    .ok_or("unknown cancellation")?;
                if let Some(expected) = self.displaced_orders.remove(&unit) {
                    if name != expected {
                        return Err(format!("expulsion expected {expected}, got {name}").into());
                    }
                    return Ok(());
                }
                if name == "cancel_move" && self.delayed_orders.get(&unit) == Some(&19) {
                    self.delayed_orders.remove(&unit);
                    return Ok(());
                }
                if a.phase.as_deref() == Some("opening") {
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
                    target: seat(a.choice.ok_or("missing choice")?.try_into()?),
                }),
            ),
            // Windows records both sides of an agreed declaration.
            // The first call belongs to the active player, the second to the respondent.
            "friendship" if a.flag == Some(1) => {
                use c6_sim::diplomacy::deals::Order;
                let other = seat(a.choice.ok_or("missing choice")?.try_into()?);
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
            "denounce" if a.flag == Some(1) => self.issue(
                actor,
                Command::Diplomacy(DiplomacyOrder::Denounce {
                    target: seat(a.choice.ok_or("missing choice")?.try_into()?),
                }),
            ),
            "declare_war" => {
                use c6_sim::state::diplomacy::WarCause::*;
                // Types.Hash in the Windows gameplay database (KIND_WAR).
                let target = seat(a.choice.ok_or("missing choice")?.try_into()?);
                let cause = match a.arg.as_ref().copied().ok_or("missing declaration cause")? as i32
                {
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
                self.issue_with_expulsions(
                    actor,
                    Command::Diplomacy(DiplomacyOrder::DeclareWarWithCause { target, cause }),
                )
            }
            "player_operation" if a.type_key.as_deref() == Some("BRIBE_CLAN") => {
                let camp = c6_core::PlotId::new(
                    a.field(0x0d893a64).ok_or("missing 0d893a64")?.try_into()?,
                );
                let command = Command::Combat(c6_sim::CombatOrder::ClanDeal {
                    camp,
                    deal: c6_rules::barbarians::ClanDeal::Bribe,
                });
                let processed = a.operation()?.processed_at;
                match self.sim.step(actor, command) {
                    Ok(()) if processed.is_some() => Ok(()),
                    Ok(()) => Err("native declined the clan bribe".into()),
                    Err(c6_sim::CommandError::Rule(reason))
                        if processed.is_none() && reason == "unavailable clan deal" =>
                    {
                        Ok(())
                    }
                    Err(e) => {
                        Err(format!("bribe at {camp:?}, processed at {processed:?}: {e:?}").into())
                    }
                }
            }
            "player_operation" => {
                if a.operation()?.processed_at.is_none() {
                    return Err("missing player operation execution".into());
                }
                if a.type_key.as_deref() == Some("SET_ESCAPE_ROUTE") {
                    let native = a.field(0xc26f6f5b).ok_or("missing c26f6f5b")?.try_into()?;
                    let spy = *self
                        .spies
                        .get(&(actor, native))
                        .ok_or("unknown escaping spy")?;
                    let order = orders::spy(&self.sim, spy, a).ok_or("unknown escape route")?;
                    return self.issue(actor, order);
                }
                if a.type_key.as_deref() == Some("MOVE_GREAT_WORK") {
                    return self.move_work(actor, a);
                }
                self.issue(
                    actor,
                    orders::player(a).ok_or("unsupported player operation")?,
                )
            }
            "found_pantheon" => {
                let belief =
                    orders::belief(self.sim.state(), a.key.as_deref().ok_or("missing key")?)
                        .ok_or("unknown belief")?;
                self.issue(
                    actor,
                    Command::Religion(c6_sim::ReligionOrder::FoundPantheon { belief }),
                )
            }
            "city_command"
                if matches!(
                    a.type_key.as_deref(),
                    Some("CITYCOMMAND_DESTROY" | "CITYCOMMAND_RANGE_ATTACK")
                ) =>
            {
                let local = a.operation()?.city.ok_or("missing city")?.try_into()?;
                let city = if a.type_key.as_deref() == Some("CITYCOMMAND_DESTROY") {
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
                if a.type_key.as_deref() == Some("CITYCOMMAND_PURCHASE")
                    && a.params()?.purchase_mode == Some(4) =>
            {
                let city = self.city(
                    actor,
                    a.operation()?.city.ok_or("missing city")?.try_into()?,
                )?;
                let plot = coordinate(
                    a.params()?.x.ok_or("missing x")?.try_into()?,
                    a.params()?.y.ok_or("missing y")?.try_into()?,
                )?;
                self.issue(actor, Command::City(CityOrder::PurchasePlot { city, plot }))
            }
            "city_command" if a.type_key.as_deref() == Some("CITYCOMMAND_SET_FOCUS") => {
                let city = self.city(
                    actor,
                    a.operation()?.city.ok_or("missing city")?.try_into()?,
                )?;
                // SetFocus v1, zero modifiers, directive Favor, yield Food.
                let enabled = match a.params()?.wire.as_deref() {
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
            "offer_delegation" | "offer_embassy" => {
                let target = seat(a.target.ok_or("missing target")?.try_into()?);
                let mission = if name == "offer_delegation" {
                    DiplomaticMission::Delegation
                } else {
                    DiplomaticMission::Embassy
                };
                // Losing the last city during opening doesn't stop the native
                // controller. A refused proposal never reaches the treasury.
                if actor == s.active_player() && s.players().get(actor).is_some_and(|p| !p.alive) {
                    use c6_sim::runtime::Controller;
                    return match self
                        .controller
                        .diplomatic_proposal(s, target, actor, mission)
                    {
                        Some(false) => Ok(()),
                        _ => Err("expected refusal of defeated player's proposal".into()),
                    };
                }
                self.issue(
                    actor,
                    Command::Diplomacy(DiplomacyOrder::OfferMission { target, mission }),
                )
            }
            "envoy" => self.issue(
                actor,
                Command::Diplomacy(DiplomacyOrder::SendEnvoy {
                    city_state: seat(a.choice.ok_or("missing choice")?.try_into()?),
                }),
            ),
            "slot_policy" | "government" => self.issue(actor, policy_command(s, actor, a)?),
            "deal" => self.deal(actor, a),
            "production_pop" | "production_clear" => {
                let city = self.city(
                    actor,
                    a.operation()?.city.ok_or("missing city")?.try_into()?,
                )?;
                let s = self.sim.state();
                // A contract can finish before UpdateWorkingContract runs.
                // PopFront on an empty queue is then a no-op.
                let len = s.cities().get(city).ok_or("lost city")?.queue.len();
                let count = if name == "production_pop" {
                    len.min(1)
                } else {
                    len
                };
                for index in (0..count).rev() {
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
                if name == "unit_operation" && a.operation()?.append != Some(0) {
                    return Err("unsupported appended unit operation".into());
                }
                if a.unit_key.as_deref() == Some("UNIT_SPY") {
                    return self.spy_call(actor, a);
                }
                if self.pending.is_some() {
                    return Err("unfinished request".into());
                }
                let id = self.sample(
                    a.before()?,
                    a.unit_key.as_deref().ok_or("missing unit type")?,
                )?;
                let event = a.event_index;
                // Manager::Add clears a replacement queue before looking
                // up its handler. NO_OPERATION therefore can cancel a move.
                if name == "unit_operation"
                    && a.operation()?.handler == Some(-1)
                    && a.operation()?.hash.as_deref() == Some("00000000")
                    && a.operation()?.parameters.is_none()
                    && a.operation()?.mode == Some(0)
                    && a.operation()?.append == Some(0)
                {
                    let before = a.before()?;
                    let unit = self.sim.state().units().get(id).ok_or("missing unit")?;
                    match unit.orders.kind() {
                        None if before.queue.ok_or("missing queue")? == 0
                            && before.front.ok_or("missing front")? == -1 => {}
                        Some(c6_sim::state::UnitOperation::MoveTo { .. })
                            if before.queue.ok_or("missing queue")? == 1
                                && before.front.ok_or("missing front")? == 19 =>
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
                // Tactical::ExecutePromotions clears the queue directly, before
                // CanStart. With no movement left even the promotion command
                // is absent. The next request then sees ACTIVITY_OPERATION
                // with no front, unlike an ordinary cancellation.
                let before = a.before()?;
                let promotion = a.type_key.as_deref() == Some("UNITCOMMAND_PROMOTE")
                    && a.callers.get(0).is_some_and(|c| c == "506d90");
                if promotion && before.queue != Some(0) {
                    return Err("expected tactical promotion to clear orders".into());
                }
                if let Some(unit) = self.sim.state().units().get(id)
                    && unit.has_pending_operation()
                    && (promotion
                        || before.activity == "490cc8e1"
                            && before.queue == Some(0)
                            && before.front == Some(-1)
                            && unit.orders.activity == c6_sim::state::Activity::Operation
                            && unit.can_promote())
                {
                    self.issue(
                        actor,
                        Command::Movement(MovementOrder::ClearForPromotion { unit: id }),
                    )?;
                }
                // A newly trained partner can be consumed before its first
                // sample. The low half of the handle is its owner-local slot.
                if matches!(
                    a.type_key.as_deref(),
                    Some(
                        "UNITCOMMAND_ENTER_FORMATION"
                            | "UNITCOMMAND_FORM_CORPS"
                            | "UNITCOMMAND_FORM_ARMY"
                    )
                ) {
                    let partner = a
                        .params()?
                        .target_id
                        .ok_or("missing target_id")?
                        .try_into()?;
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
                self.displaced_orders.remove(&id);
                // Homeland names bands directly. The recording includes the
                // name draws but omits the localized string.
                if a.type_key.as_deref() == Some("UNITOPERATION_TOURISM_BOMB")
                    && self.sim.state().unit_name(id).is_none()
                {
                    self.issue(
                        actor,
                        Command::Culture(c6_sim::CultureOrder::NameBand {
                            unit: id,
                            name: format!("Band {}", a.unit.ok_or("missing unit")?),
                        }),
                    )?;
                }
                let order =
                    orders::unit(&self.sim, &self.units, id, a).ok_or("unsupported unit order")?;
                // Tactical still visits delayed roster slots, including a
                // reinforcement consumed by FormCorps. With moves left the
                // invalid operation is removed immediately. An exhausted unit
                // retains it until cleanup. Neither emits UnitOperationStarted.
                let before = a.before()?;
                if name == "unit_operation"
                    && a.type_key.as_deref() == Some("UNITOPERATION_MOVE_TO")
                    && before.x == -9999
                    && before.y == -9999
                    && a.operation()?.handler == Some(19)
                    && a.operation()?.append == Some(0)
                    && self.sim.state().units().get(id).is_none()
                {
                    self.check_delayed(
                        actor,
                        before.id,
                        before,
                        a.unit_key.as_deref().ok_or("unit key")?,
                    )?;
                    let prior = self.delayed_orders.remove(&id);
                    if before.queue.ok_or("missing queue")? != u32::from(prior.is_some())
                        || before.front.ok_or("missing front")? != prior.unwrap_or(-1)
                    {
                        return Err("unexpected prior order on a delayed unit".into());
                    }
                    let mut expected: crate::archive::Unit =
                        rkyv::Deserialize::deserialize(before, &mut rkyv::Infallible).unwrap();
                    if prior.is_some() {
                        expected.activity = "6b25012e".into();
                    }
                    if before.moves == 0 {
                        self.delayed_orders.insert(id, 19);
                        expected.queue = Some(1);
                        expected.front = Some(19);
                    } else {
                        expected.queue = Some(0);
                        expected.front = Some(-1);
                    }
                    self.pending = Some((event, Subject::DelayedMove(id, order, expected)));
                    return Ok(());
                }
                let request = if name == "unit_operation" {
                    let started = self
                        .sim
                        .submit_operation(actor, order)
                        .map_err(|e| format!("{e:?}"))?;
                    Some((
                        i64::from(a.operation()?.handler.ok_or("missing handler")?),
                        started,
                    ))
                } else {
                    // The controller may clear the old roster slot before cleanup.
                    // The successor never inherits this move.
                    let departing = match &order {
                        Command::Unit(c6_sim::UnitOrder::MergeUnits { reinforcement, .. }) => {
                            self.reinforcements
                                .insert(*reinforcement, self.sim.snapshot());
                            Some(*reinforcement)
                        }
                        _ if a.type_key.as_deref() == Some("UNITCOMMAND_UPGRADE") => Some(id),
                        _ => None,
                    };
                    if let Some(unit) = departing
                        && let Some(u) = self.sim.state().units().get(unit)
                    {
                        use c6_sim::state::UnitOperation;
                        // A consumed reinforcement can still have a pending
                        // coastal raid when Tactical replaces it with MoveTo.
                        match u.orders.kind() {
                            Some(UnitOperation::MoveTo { .. }) => {
                                self.delayed_orders.insert(unit, 19);
                            }
                            Some(UnitOperation::CoastalRaid { .. }) => {
                                self.delayed_orders.insert(unit, 22);
                            }
                            _ => {}
                        }
                    }
                    self.issue(actor, order)?;
                    None
                };
                self.pending = Some((event, Subject::Unit(id, request)));
                Ok(())
            }
            "city_operation" | "city_command"
                if a.type_key.as_deref() == Some("CITYOPERATION_BUILD")
                    || a.type_key.as_deref() == Some("CITYCOMMAND_PURCHASE") =>
            {
                let city = self.city(
                    actor,
                    a.operation()?.city.ok_or("missing city")?.try_into()?,
                )?;
                let name = a.params()?.item.as_deref().ok_or("unknown build")?;
                let r = self.sim.rules();
                let item = if name.starts_with("UNIT_") {
                    use c6_rules::MilitaryFormation::{Army, Corps};
                    let kind = r
                        .units
                        .iter()
                        .find(|d| d.key.eq_ignore_ascii_case(key(name)))
                        .ok_or("unit")?
                        .kind;
                    match a.params()?.formation.as_ref().copied() {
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
                    let p = a.params()?;
                    let plot = if p.x == Some(-9999) && p.y == Some(-9999) {
                        None
                    } else {
                        Some(coordinate(
                            p.x.ok_or("missing x")?.try_into()?,
                            p.y.ok_or("missing y")?.try_into()?,
                        )?)
                    };
                    if a.type_key.as_deref() == Some("CITYOPERATION_BUILD") {
                        // The proposed plot need not be the existing construction site.
                        let request = c6_sim::state::ConstructionRequest::Wonder {
                            kind: wonder.kind,
                            plot,
                        };
                        let command = Command::City(CityOrder::Construct {
                            city,
                            request,
                            placement: QueuePlacement::Exclusive,
                        });
                        // Build::Start repeats CanConstruct. A rejected proposal
                        // leaves the queue empty for the later production pass.
                        return match self.sim.step(actor, command) {
                            Ok(()) => Ok(()),
                            Err(c6_sim::CommandError::Rule(reason))
                                if reason == "resource cannot be harvested"
                                    && self
                                        .sim
                                        .state()
                                        .cities()
                                        .get(city)
                                        .unwrap()
                                        .queue
                                        .is_empty()
                                    && self.controller.retries_production(a) =>
                            {
                                Ok(())
                            }
                            Err(e) => Err(format!("{e:?} for {actor:?} building {name}").into()),
                        };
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
                    let plot = coordinate(
                        a.params()?.x.ok_or("missing x")?.try_into()?,
                        a.params()?.y.ok_or("missing y")?.try_into()?,
                    )?;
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
                let order = if a.type_key.as_deref() == Some("CITYCOMMAND_PURCHASE") {
                    use c6_sim::economy::Currency;
                    let currency = match a.params()?.yield_index.ok_or("missing yield_index")? {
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
    let mut args = args.peekable();
    let mut trace = if args.peek().is_some_and(|a| a == "--trace-state") {
        args.next();
        Some(std::io::BufWriter::new(std::fs::File::create_new(
            args.next().ok_or("--trace-state FILE")?,
        )?))
    } else {
        None
    };
    let dir = Path::new(&path);
    let archive = if dir.is_dir() {
        dir.join("game.c6replay")
    } else {
        dir.to_owned()
    };
    if args.next().is_some() {
        return Err("usage: --from-start RUN [--trace-state FILE]".into());
    }
    let data = Recording::open(&archive)?;
    let (header, start, tech, civic) = data.setup.as_ref().ok_or("missing opening")?;
    let mut saves = data.checkpoints.iter();
    let first = saves.next().ok_or("missing first checkpoint")?;
    if first.row != 0
        || data
            .events
            .first()
            .is_none_or(|e| !matches!(e.kind, Kind::Frame))
    {
        return Err("missing opening frame".into());
    }
    let mut sim = opening::load(header, start)?;
    opening::research(&mut sim, tech, civic)?;
    let mut run = Run {
        sim,
        units: HashMap::new(),
        cities: HashMap::new(),
        works: HashMap::new(),
        pending: None,
        delayed_orders: HashMap::new(),
        reinforcements: HashMap::new(),
        displaced_orders: HashMap::new(),
        schedule: Default::default(),
        running_raids: None,
        spies: HashMap::new(),
        controller: Recorded::new(data.clone(), 1..data.events.len()),
    };
    run.sim.runtime_mut().controller = Some(run.controller.clone());
    for u in start.units.iter() {
        run.sample(u, u.unit_key.as_str())?;
    }
    if run.units.len() != run.sim.state().units().iter().count() {
        return Err("opening roster mismatch".into());
    }
    let mut terminal = false;
    let mut frame_count = 1;
    run.extra(first)?;
    while let Some((i, _)) = run.controller.next()? {
        let a = &data.events[i];
        if terminal {
            let Kind::Footer {
                winner,
                frames,
                condition: expected,
            } = &a.kind
            else {
                return Err("missing footer".into());
            };
            if *frames != frame_count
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
            if expected.as_str() != condition || a.turn != v.turn || seat(*winner) != v.winner {
                return Err(format!("unexpected victory {v:?}, expected {a}").into());
            }
            println!(
                "seed {} matched {frame_count} frames through {v:?}",
                header.seed
            );
            return Ok(());
        }
        let frame = if matches!(a.kind, Kind::Frame) {
            let f = saves.next().ok_or("missing checkpoint")?;
            if f.row as usize != i || f.step != a.step || f.turn != a.turn {
                return Err("wrong checkpoint".into());
            }
            terminal = f.terminal;
            frame_count += 1;
            Some(f)
        } else {
            None
        };
        let result = if let Some(f) = frame {
            run.boundary(f)
        } else {
            run.step(a)
        };
        if let Some(out) = trace.as_mut()
            && matches!(a.kind, Kind::Phase)
            && a.name.as_deref() == Some("activate")
            && result.is_ok()
            && let Some(map) = run.sim.state().initial_danger()
        {
            let risk: Vec<_> = map.iter().enumerate().filter(|(_, v)| **v != 0).collect();
            writeln!(
                out,
                "{}",
                json!({"turn":a.turn,"event":a.event_index,"owner":a.owner.ok_or("missing owner")?,"risk":risk})
            )?;
        }
        if let Err(e) = run.controller.check().and(result).and_then(|()| {
            if let Some(f)=frame {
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
                        json!({"file":f.file.as_str(),"workers":workers,"shores":shores,"ages":ages,"balances":balances})
                    )?;
                }
                run.extra(f)
            } else {
                Ok(())
            }
        }) {
            return Err(format!(
                "seed {} after {i} rows, turn {} step {} {a}: {e}",
                header.seed, a.turn, a.step
            )
            .into());
        }
    }
    Err("no terminal result".into())
}
