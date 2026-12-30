use super::WorldMut;
use crate::state::air::{Base, Flight};
use c6_core::{PlotId, UnitId};

impl WorldMut<'_> {
    pub fn base_aircraft(&mut self, unit: UnitId, base: Base) {
        self.operation(|this| {
            let owner = this.state.units.get(unit).unwrap().owner;
            if let Some(i) = this.state.flights.iter().position(|f| f.unit == unit) {
                // MoveChild appends to the receiving parent's list. Returning
                // from a patrol to the same parent keeps the original order.
                this.state.flights[i].patrol = None;
                if this.state.flights[i].base != base {
                    let mut flight = this.state.flights.remove(i);
                    flight.base = base;
                    this.state.flights.push(flight);
                }
            } else {
                this.state.flights.push(Flight {
                    unit,
                    base,
                    patrol: None,
                    last_intercept: None,
                });
            }
            this.state.changed(super::Change::UnitStats(
                this.state.units.get(unit).unwrap().plot,
            ));
            this.refresh_sight(owner);
        })
    }

    pub fn patrol(&mut self, unit: UnitId, plot: Option<PlotId>) {
        self.operation(|this| {
            if let Some(index) = this.state.flights.iter().position(|f| f.unit == unit) {
                let base = this.state.flights[index].base;
                let destination = plot.or_else(|| base.plot(this.state)).expect("live base");
                this.move_one(unit, destination);
                this.state.flights[index].patrol = plot;
                let owner = this.state.units.get(unit).unwrap().owner;
                this.state.changed(super::Change::UnitStats(
                    this.state.units.get(unit).unwrap().plot,
                ));
                this.refresh_sight(owner);
            }
        })
    }

    /// HOLD replaces INTERCEPT without returning the aircraft to its base.
    pub fn suspend_patrol(&mut self, unit: UnitId) {
        self.operation(|this| {
            if let Some(f) = this.state.flights.iter_mut().find(|f| f.unit == unit)
                && f.patrol.take().is_some()
            {
                let owner = this.state.units.get(unit).unwrap().owner;
                this.state.changed(super::Change::UnitStats(
                    this.state.units.get(unit).unwrap().plot,
                ));
                this.refresh_sight(owner);
            }
        })
    }

    pub fn record_interception(&mut self, unit: UnitId) {
        if let Some(f) = self.state.flights.iter_mut().find(|f| f.unit == unit) {
            f.last_intercept = Some(self.state.turn);
        }
    }

    pub(super) fn destroy_base(&mut self, base: Base) {
        self.operation(|this| {
            while let Some(i) = this.state.flights.iter().position(|f| f.base == base) {
                let flight = this.state.flights.remove(i);
                this.delay_unit_death(flight.unit);
            }
        })
    }
}
