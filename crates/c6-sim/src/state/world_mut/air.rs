use super::WorldMut;
use crate::state::air::{Base, Flight};
use c6_core::{PlotId, UnitId};

impl WorldMut<'_> {
    pub fn base_aircraft(&mut self, unit: UnitId, base: Base) {
        let owner = self.state.units.get(unit).unwrap().owner;
        if let Some(i) = self.state.flights.iter().position(|f| f.unit == unit) {
            // MoveChild appends to the receiving parent's list. Returning
            // from a patrol to the same parent keeps the original order.
            self.state.flights[i].patrol = None;
            if self.state.flights[i].base != base {
                let mut flight = self.state.flights.remove(i);
                flight.base = base;
                self.state.flights.push(flight);
            }
        } else {
            self.state.flights.push(Flight {
                unit,
                base,
                patrol: None,
                last_intercept: None,
            });
        }
        self.state.changed(super::Change::UnitStats(
            self.state.units.get(unit).unwrap().plot,
        ));
        self.refresh_sight(owner);
    }

    pub fn patrol(&mut self, unit: UnitId, plot: Option<PlotId>) {
        if let Some(index) = self.state.flights.iter().position(|f| f.unit == unit) {
            let base = self.state.flights[index].base;
            let destination = plot.or_else(|| base.plot(self.state)).expect("live base");
            self.move_one(unit, destination);
            self.state.flights[index].patrol = plot;
            let owner = self.state.units.get(unit).unwrap().owner;
            self.state.changed(super::Change::UnitStats(
                self.state.units.get(unit).unwrap().plot,
            ));
            self.refresh_sight(owner);
        }
    }

    /// HOLD replaces INTERCEPT without returning the aircraft to its base.
    pub fn suspend_patrol(&mut self, unit: UnitId) {
        if let Some(f) = self.state.flights.iter_mut().find(|f| f.unit == unit)
            && f.patrol.take().is_some()
        {
            let owner = self.state.units.get(unit).unwrap().owner;
            self.state.changed(super::Change::UnitStats(
                self.state.units.get(unit).unwrap().plot,
            ));
            self.refresh_sight(owner);
        }
    }

    pub fn record_interception(&mut self, unit: UnitId) {
        if let Some(f) = self.state.flights.iter_mut().find(|f| f.unit == unit) {
            f.last_intercept = Some(self.state.turn);
        }
    }

    pub(super) fn destroy_base(&mut self, base: Base) {
        while let Some(i) = self.state.flights.iter().position(|f| f.base == base) {
            let flight = self.state.flights.remove(i);
            self.delay_unit_death(flight.unit);
        }
    }
}
