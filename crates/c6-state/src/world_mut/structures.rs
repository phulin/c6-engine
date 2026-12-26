//! Building, district and wonder mutations with board and city membership updates.
use super::{Base, Delta, District, WorldMut};
use c6_core::{BuildingKind, CityId, DistrictId, EntityId, PlayerId, PlotId, WonderKind};

impl WorldMut<'_> {
    // XP2 tears down the old city's buildings and invokes
    // OnConstructionComplete for every surviving building on transfer.
    pub(super) fn transfer_reactor(&mut self, city: CityId) {
        let reactors = &mut self.state.climate.disasters.reactors;
        if let Some(i) = reactors.iter().position(|r| r.city == city) {
            let mut reactor = reactors.remove(i);
            reactor.age = 0;
            reactor.last_accident_turn = None;
            reactors.push(reactor);
            self.deltas.push(Delta::ClimateChanged);
        }
    }

    pub(super) fn remove_reactors(&mut self, remove: impl Fn(&crate::disasters::Reactor) -> bool) {
        let reactors = &mut self.state.climate.disasters.reactors;
        let before = reactors.len();
        reactors.retain(|r| !remove(r));
        if reactors.len() != before {
            self.deltas.push(Delta::ClimateChanged);
        }
    }

    pub fn pillage_building(&mut self, city_id: CityId, kind: BuildingKind) {
        let city = self.state.cities.get_mut(city_id).expect("live city");
        if city.has_operating_building(kind) {
            city.pillaged_buildings.insert(kind.index());
            self.deltas.push(Delta::CityBuildingsChanged {
                id: city_id,
                owner: city.owner,
            });
        }
    }

    pub fn remove_city_building(&mut self, id: CityId, kind: BuildingKind) {
        self.remove_reactors(|r| r.city == id && r.building == kind);
        self.end_assignments(id, Some(kind));
        let Some(city) = self.state.cities.get_mut(id) else {
            return;
        };
        if city.buildings.remove(kind.index()) {
            city.pillaged_buildings.remove(kind.index());
            self.deltas.push(Delta::CityBuildingsChanged {
                id,
                owner: city.owner,
            });
        }
    }

    pub fn add_city_building(&mut self, city_id: CityId, kind: BuildingKind) {
        let city = self.state.cities.get_mut(city_id).expect("live city");
        let owner = city.owner;
        city.buildings.insert(kind.index());
        city.pillaged_buildings.remove(kind.index());
        self.deltas
            .push(Delta::CityBuildingsChanged { id: city_id, owner });
    }

    pub fn insert_district(&mut self, mut district: District) -> DistrictId {
        let id = DistrictId::from_index(self.state.districts.slot_count());
        district.id = id;
        let city_id = district.city;
        let plot = district.plot;
        if district.completed {
            self.deltas.push(Delta::SightOriginChanged { plot });
        }
        let inserted = self.state.districts.insert(district);
        debug_assert_eq!(id, inserted);
        self.state.board.district[plot.index()] = id;
        let owner = {
            let city = self.state.cities.get_mut(city_id).expect("live city");
            city.districts.push(id);
            city.owner
        };
        self.deltas.push(Delta::DistrictChanged {
            id,
            city: city_id,
            owner,
            plot,
        });
        id
    }

    /// Remove an old site from all three ownership indexes on transfer.
    pub fn remove_district(&mut self, id: DistrictId) {
        let Some(d) = self.state.districts.remove(id) else {
            return;
        };
        self.remove_reactors(|r| r.plot == d.plot);
        for site in &mut self.state.board.wonder_sites {
            for link in &mut site.connections {
                if *link == Some(id) {
                    *link = None;
                }
            }
        }
        self.destroy_base(Base::Aerodrome(id));
        if self.state.board.district[d.plot.index()] == id {
            self.state.board.district[d.plot.index()] = DistrictId::NONE;
        }
        if let Some(c) = self.state.cities.get_mut(d.city) {
            c.districts.retain(|&did| did != id);
            self.deltas.push(Delta::DistrictChanged {
                id,
                city: d.city,
                owner: c.owner,
                plot: d.plot,
            });
        }
        self.deltas.push(Delta::SightOriginChanged { plot: d.plot });
    }

    pub fn edit_district(&mut self, id: DistrictId, f: impl FnOnce(&mut District)) {
        if let Some(d) = self.state.districts.get_mut(id) {
            let city = d.city;
            let plot = d.plot;
            let height = (d.kind, d.completed);
            f(d);
            if height != (d.kind, d.completed) {
                self.deltas.push(Delta::SightOriginChanged { plot });
            }
            if d.pillaged {
                for site in &mut self.state.board.wonder_sites {
                    for link in &mut site.connections {
                        if *link == Some(id) {
                            *link = None;
                        }
                    }
                }
                self.destroy_base(Base::Aerodrome(id));
            }
            let owner = self
                .state
                .cities
                .get(city)
                .map_or(PlayerId::NONE, |c| c.owner);
            self.deltas.push(Delta::DistrictChanged {
                id,
                city,
                owner,
                plot,
            });
        }
    }

    pub fn place_wonder_site(&mut self, site: crate::WonderSite) {
        debug_assert!(!self.state.board.has_structure(site.plot));
        self.state.board.wonder_sites.push(site);
        self.deltas.push(Delta::PlotChanged { plot: site.plot });
    }

    pub fn take_wonder_site(&mut self, plot: PlotId) -> Option<crate::WonderSite> {
        let sites = &mut self.state.board.wonder_sites;
        let i = sites.iter().position(|s| s.plot == plot)?;
        self.deltas.push(Delta::PlotChanged { plot });
        Some(sites.swap_remove(i))
    }

    pub(super) fn discard_city_sites(&mut self, city: CityId) {
        while let Some(plot) = self
            .state
            .board
            .wonder_sites
            .iter()
            .find(|s| s.city == city)
            .map(|s| s.plot)
        {
            if let Some(site) = self.take_wonder_site(plot) {
                for id in site.connections.into_iter().flatten() {
                    self.remove_district(id);
                }
            }
        }
    }

    pub fn complete_wonder(&mut self, kind: WonderKind, city_id: CityId, plot: PlotId) {
        self.state.wonders_built[kind.index()] = city_id;
        self.state.board.wonder[plot.index()] = kind;
        let owner = self
            .state
            .cities
            .get(city_id)
            .map_or(PlayerId::NONE, |c| c.owner);
        self.deltas
            .push(Delta::CityBuildingsChanged { id: city_id, owner });
        self.deltas.push(Delta::PlotChanged { plot });
    }
}
