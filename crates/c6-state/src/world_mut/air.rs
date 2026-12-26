use super::{Delta, WorldMut};
use crate::air::{Base, Flight};
use c6_core::{PlotId, UnitId};

impl WorldMut<'_> {
    pub fn base_aircraft(&mut self, unit: UnitId, base: Base) {
        let owner = self.state.units.get(unit).unwrap().owner;
        if let Some(flight) = self.state.flights.iter_mut().find(|f| f.unit == unit) {
            flight.base = base;
            flight.patrol = None;
        } else {
            self.state.flights.push(Flight {
                unit,
                base,
                patrol: None,
                last_intercept: None,
            });
        }
        self.deltas.push(Delta::SightChanged { owner });
    }

    pub fn patrol(&mut self, unit: UnitId, plot: Option<PlotId>) {
        if let Some(f) = self.state.flights.iter_mut().find(|f| f.unit == unit) {
            f.patrol = plot;
            let owner = self.state.units.get(unit).unwrap().owner;
            self.deltas.push(Delta::SightChanged { owner });
        }
    }

    pub fn record_interception(&mut self, unit: UnitId) {
        if let Some(f) = self.state.flights.iter_mut().find(|f| f.unit == unit) {
            f.last_intercept = Some(self.state.turn);
            let owner = self.state.units.get(unit).unwrap().owner;
            self.deltas.push(Delta::UnitChanged { id: unit, owner });
        }
    }

    pub(super) fn destroy_base(&mut self, base: Base) {
        while let Some(i) = self.state.flights.iter().position(|f| f.base == base) {
            let flight = self.state.flights.swap_remove(i);
            self.remove_unit(flight.unit);
        }
    }

    pub(super) fn move_aircraft(&mut self, carrier: UnitId, to: PlotId) {
        for flight in &mut self.state.flights {
            if flight.base == Base::Carrier(carrier) {
                let u = self.state.units.get_mut(flight.unit).unwrap();
                let from = std::mem::replace(&mut u.plot, to);
                flight.patrol = None;
                self.state.placements.arrive(u.id);
                self.deltas.push(Delta::UnitMoved {
                    id: u.id,
                    owner: u.owner,
                    from,
                    to,
                });
            }
        }
    }
}
