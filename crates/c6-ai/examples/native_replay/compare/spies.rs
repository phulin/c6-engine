//! A native spy unit disappears on dispatch and gets a fresh ID on arrival.
//! The simulator keeps one player-local agent slot throughout the journey.
use super::*;
use c6_sim::state::espionage::{Spy, post_plot};

pub(super) struct Call {
    owner: PlayerId,
    slot: u16,
    native: u32,
    operation: Option<u32>,
    rejected: Option<Value>,
}

fn check(state: &GameState, spy: Spy, row: &Sample) -> Result<()> {
    let plot = spy
        .station
        .and_then(|s| post_plot(state, s))
        .filter(|_| spy.on_map());
    let expected = expected(row)[0];
    if plot.map_or(-1, |p| p.index() as i64) != expected
        || plot.is_some() && (spy.damage != row.damage || spy.moves_spent != (row.moves == 0))
    {
        return Err(format!(
            "spy {}/{} expected plot {expected}, damage {}, moves {}, got {plot:?} {spy:?}",
            row.owner, row.id, row.damage, row.moves
        )
        .into());
    }
    Ok(())
}

impl Run {
    pub(super) fn agent(&self, owner: PlayerId, slot: u16) -> Option<Spy> {
        *self
            .sim
            .state()
            .players()
            .get(owner)?
            .espionage
            .spies
            .get(usize::from(slot))?
    }

    pub(super) fn bind_spy(&mut self, b: &Value) -> Result<u16> {
        let row: Sample = serde_json::from_value(b.clone())?;
        let owner = seat(row.owner);
        let id = (owner, row.id);
        let state = self.sim.state();
        if let Some(&slot) = self.spies.get(&id) {
            check(state, self.agent(owner, slot).ok_or("lost spy")?, &row)?;
            return Ok(slot);
        }
        let plot = coordinate(row.x.try_into()?, row.y.try_into()?)?;
        let mut matches = state
            .players()
            .get(owner)
            .ok_or("missing spy owner")?
            .espionage
            .spies
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                let spy = (*entry)?;
                (spy.on_map()
                    && post_plot(state, spy.station?) == Some(plot)
                    && !self
                        .spies
                        .iter()
                        .any(|(&(p, _), &slot)| p == owner && usize::from(slot) == i))
                .then_some((i, spy))
            });
        let first = matches
            .next()
            .ok_or_else(|| format!("missing spy {id:?} at {plot:?}"))?;
        // Simultaneous arrivals can share a capital. Use the same
        // owner-local unit slot as for other co-located recruits.
        let (index, spy) = if let Some(second) = matches.next() {
            let slot = (row.id & 0xffff) as usize;
            let Some((n, c6_sim::state::UnitInstance::Spy(bound))) = state
                .players()
                .get(owner)
                .and_then(|p| p.next_unit_instance(slot))
            else {
                return Err(format!("missing spy {id:?} in roster").into());
            };
            [first, second]
                .into_iter()
                .chain(matches)
                .find(|&(i, _)| n == slot && i == usize::from(bound))
                .ok_or_else(|| format!("ambiguous spy {id:?} at {plot:?}"))?
        } else {
            first
        };
        check(state, spy, &row)?;
        let slot = index.try_into()?;
        self.spies.insert(id, slot);
        Ok(slot)
    }

    pub(super) fn spy_call(&mut self, owner: PlayerId, a: &Value) -> Result<()> {
        if self.pending.is_some() {
            return Err("overlapping spy call".into());
        }
        let native = number(a, "unit")?;
        let mut call = Call {
            owner,
            slot: 0,
            native,
            operation: None,
            rejected: None,
        };
        if a["kind"] == "effect" {
            // Automation has already spent the movement in EndTurn.
            call.slot = *self
                .spies
                .get(&(owner, native))
                .ok_or("unbound automatic spy")?;
        } else {
            if a["before"]["owner"] != a["owner"] || a["before"]["id"] != native {
                return Err("wrong spy".into());
            }
            call.slot = self.bind_spy(&a["before"])?;
            if a["name"] == "unit_operation" {
                call.operation = Some(number(a, "handler")?);
            }
            let order = orders::spy(&self.sim, call.slot, a).ok_or("unknown spy order")?;
            match self.sim.step(owner, order) {
                Ok(()) => (),
                Err(c6_sim::CommandError::Rule(_)) if call.operation.is_some() => {
                    call.rejected = Some(a["before"].clone());
                }
                Err(e) => return Err(format!("spy order: {e:?}").into()),
            }
        }
        self.pending = Some((
            a["event_index"].as_u64().ok_or("missing spy request")?,
            Subject::Spy(call),
        ));
        Ok(())
    }

    pub(super) fn spy_return(&mut self, call: Call, a: &Value) -> Result<()> {
        let after = &a["after"];
        let spy = self.agent(call.owner, call.slot);
        if let Some(handler) = call.operation {
            let starts = a["starts"].as_array().ok_or("missing spy starts")?;
            if let Some(before) = call.rejected {
                if !starts.is_empty() || before != *after {
                    return Err("sim rejected a spy operation that changed native state".into());
                }
                return Ok(());
            }
            let started =
                spy.is_some_and(|agent| agent.station.is_some_and(|s| s.assignment.is_some()));
            let queued = started || spy.is_some_and(|agent| agent.pending_travel);
            if starts.len() != usize::from(started)
                || after["front"] != if queued { i64::from(handler) } else { -1 }
                || after["queue"] != usize::from(queued)
            {
                return Err(format!(
                    "expected spy operation {handler}, got {after} with starts {starts:?}"
                )
                .into());
            }
        }
        if after.is_null() {
            self.spies.remove(&(call.owner, call.native));
            return if spy.is_none() {
                Ok(())
            } else {
                Err("expected spy removal".into())
            };
        }
        let row: Sample = serde_json::from_value(after.clone())?;
        if (seat(row.owner), row.id) != (call.owner, call.native) {
            return Err("wrong spy result".into());
        }
        check(self.sim.state(), spy.ok_or("lost spy")?, &row)
    }
}
