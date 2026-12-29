//! Building, district and wonder mutations with board and city membership updates.
use super::{Base, Delta, District, SightImprovement, WonderStatus, WorldMut};
use crate::governors::RenewableSource;
use c6_core::{
    BuildingKind, CityId, DistrictId, EntityId, ImprovementKind, PlayerId, PlotId, WonderKind,
};
use c6_rules::CompiledRules;

impl WorldMut<'_> {
    pub fn create_relic(
        &mut self,
        slot: crate::works::Slot,
        index: u8,
        creator: c6_core::UnitId,
        source: crate::works::RelicSource,
    ) {
        let origin = self.state.cities.get(slot.city).unwrap().owner;
        let turn = self.state.turn();
        self.state.relic_history.push(crate::works::Relic {
            index,
            origin,
            turn,
            source,
        });
        self.edit_works(slot.city, |works| {
            // GetFreeSlot returns a row-relative index. AddGreatWorkToSlot
            // writes that index in the first row even after a Palace rebuild.
            works.retain(|w| w.slot != slot);
            works.push(crate::works::Work {
                authorship: None,
                kind: c6_rules::WorkKind::Relic,
                relic: Some(index),
                artifact: None,
                creator,
                slot,
                movable_on: turn,
            })
        });
    }

    pub fn report_builder(&mut self, unit: c6_core::UnitId, change: crate::delta::BuilderChange) {
        if let Some(u) = self.state.units.get(unit) {
            self.deltas
                .push(Delta::Builder(crate::delta::BuilderReport {
                    player: u.owner,
                    unit,
                    change,
                }));
        }
    }

    /// Adjust the stored build allowance. Great People keep their
    /// independent action counter in Unit::charges and bypass this path.
    pub fn change_build_charges(&mut self, unit: c6_core::UnitId, amount: i32) -> u8 {
        let previous = self.state.units.get(unit).unwrap().charges;
        if amount == 0 {
            return previous;
        }
        let remaining = i32::from(previous).saturating_add(amount).clamp(0, 255) as u8;
        self.edit_unit(unit, |u| u.charges = remaining);
        self.report_builder(
            unit,
            crate::delta::BuilderChange::Charges {
                previous,
                remaining,
            },
        );
        remaining
    }

    /// Single-player completion summaries precede removal of competing orders.
    pub fn report_wonder_completion(&mut self, owner: PlayerId, kind: WonderKind, plot: PlotId) {
        use crate::delta::{WonderNotice, WonderReport};
        for (player, p) in self.state.players.iter() {
            if player == owner || !p.alive || p.human_difficulty.is_none() {
                continue;
            }
            let met = self.state.diplomacy.has_met(player, owner);
            self.deltas.push(Delta::WonderNotice(WonderReport {
                player,
                kind,
                notice: WonderNotice::Completed {
                    builder: met.then_some(owner),
                    plot: (met && p.visible.contains(plot.index())).then_some(plot),
                },
            }));
        }
    }

    pub fn report_wonder_loss(&mut self, city: CityId, kind: WonderKind, salvage: i32) {
        use crate::delta::{WonderNotice, WonderReport};
        if let Some(c) = self.state.cities.get(city) {
            self.deltas.push(Delta::WonderNotice(WonderReport {
                player: c.owner,
                kind,
                notice: WonderNotice::Failed { city, salvage },
            }));
        }
    }

    /// Keep the warning in sequence with population and border changes.
    pub fn report_growth_warning(&mut self, city: CityId, warning: crate::delta::GrowthWarning) {
        if let Some(c) = self.state.cities.get(city) {
            self.deltas
                .push(Delta::CityGrowth(crate::delta::GrowthReport {
                    player: c.owner,
                    city,
                    warning,
                }));
        }
    }

    pub fn report_loyalty_warning(&mut self, city: CityId) {
        if let Some(c) = self.state.cities.get(city) {
            let player = c.owner;
            self.deltas.push(Delta::CityLosingLoyalty { player, city });
        }
    }

    pub fn report_city_religion(&mut self, city: CityId, change: crate::delta::CityReligionChange) {
        if let Some(c) = self.state.cities.get(city) {
            self.deltas
                .push(Delta::CityReligion(crate::delta::CityReligionReport {
                    player: c.owner,
                    city,
                    change,
                }));
        }
    }

    pub fn report_city_population(&mut self, city: CityId) {
        if let Some(c) = self.state.cities.get(city) {
            self.deltas
                .push(Delta::CityPopulation(crate::delta::CityPopulationReport {
                    player: c.owner,
                    city,
                    population: c.population,
                }));
        }
    }

    pub fn report_city_plot(
        &mut self,
        city: CityId,
        plot: PlotId,
        change: crate::delta::CityPlotChange,
    ) {
        if let Some(c) = self.state.cities.get(city) {
            self.deltas
                .push(Delta::CityPlot(crate::delta::CityPlotReport {
                    player: c.owner,
                    city,
                    plot,
                    change,
                }));
        }
    }

    /// Rules::Cities::MarkAdjacentCitiesNavigable applies to existing
    /// cities of any owner. Repair only restores the canal's own domain.
    pub fn mark_adjacent_cities_navigable(&mut self, canal: PlotId) {
        for plot in self
            .state
            .board
            .geometry()
            .neighbors_raw(canal)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if self.state.city_at_plot(plot).is_some() && !self.state.board.center_sea_access(plot)
            {
                self.state.board.canal_centers.push(plot);
                self.deltas.push(Delta::PlotChanged { plot });
            }
        }
    }

    // XP2 resolves holy cities at their founding coordinates. Preserve the
    // immutable founding moment across razes and bind only the new city ID.
    pub(super) fn restore_holy_city(&mut self, plot: PlotId, city: CityId) {
        for (id, faith) in self.state.religions.iter_mut() {
            if faith.holy_city.is_none()
                && self
                    .state
                    .history
                    .contains(&(faith.founder, crate::MomentKey::ReligionFounded(id, plot)))
            {
                faith.holy_city = city;
                self.deltas.push(Delta::ReligionChanged {
                    player: faith.founder,
                });
            }
        }
    }

    pub(super) fn clear_holy_city(&mut self, city: CityId) {
        for (_, faith) in self.state.religions.iter_mut() {
            if faith.holy_city == city {
                faith.holy_city = CityId::NONE;
                self.deltas.push(Delta::ReligionChanged {
                    player: faith.founder,
                });
            }
        }
    }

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

    pub fn set_improvement(&mut self, plot: PlotId, kind: ImprovementKind) {
        self.set_improvement_by(plot, kind, self.state.board.owner(plot));
    }

    // Pillage, destruction and replacement all withdraw active modifiers.
    // A damaged site can still have a power source after annexation.
    fn retract_improvement_effects(&mut self, rules: &CompiledRules, plot: PlotId) {
        let b = &self.state.board;
        let (Some(kind), Some(city)) = (b.improvement(plot), b.city_owner(plot)) else {
            return;
        };
        if rules
            .improvements
            .get(kind.index())
            .is_some_and(|d| d.renewable_power > 0)
        {
            // ChangeFreePower rebuilds the consumer list even on withdrawal.
            // The live amount follows the board and temporary deliveries stay put.
            if b.improvement_power_sources(plot) > 0
                && self
                    .state
                    .cities
                    .get(city)
                    .is_some_and(|c| !c.pending_power_changes.is_empty())
            {
                self.edit_city(city, |c| c.refresh_power_demand(rules));
            }
            return;
        }
        // Growth and unit production use signed Q8 changes, leaving one tick on removal.
        if let Some(mode) = &rules.industry
            && !b.is_improvement_pillaged(plot)
            && mode.enterprise(kind)
            && let Some(resource) = b.resource(plot)
        {
            use c6_rules::IndustryEffect::*;
            match mode.effects[resource.index()] {
                Some(Growth) => self.edit_city(city, |c| c.growth_rounding_q8 -= 1),
                Some(Military) => self.edit_city(city, |c| c.industry_rounding.military -= 1),
                Some(Civilian) => self.edit_city(city, |c| c.industry_rounding.civilian -= 1),
                _ => {}
            }
        }
    }

    pub fn remove_improvement(&mut self, rules: &CompiledRules, plot: PlotId) {
        self.retract_improvement_effects(rules, plot);
        self.set_improvement(plot, ImprovementKind::NONE);
    }

    pub fn build_improvement(
        &mut self,
        rules: &CompiledRules,
        plot: PlotId,
        kind: ImprovementKind,
        builder: Option<PlayerId>,
    ) {
        if self.state.board.improvement(plot) != Some(kind) {
            self.retract_improvement_effects(rules, plot);
        }
        self.set_improvement_by(plot, kind, builder);
    }

    fn detach_renewable(&mut self, plot: PlotId) {
        if let Some(city) = self.state.board.city_owner(plot)
            && self
                .state
                .cities
                .get(city)
                .is_some_and(|c| !c.pending_renewables.is_empty())
        {
            self.edit_city(city, |c| {
                c.pending_renewables
                    .retain(|&s| s != RenewableSource::Improvement(plot))
            });
        }
    }

    pub fn set_improvement_by(
        &mut self,
        plot: PlotId,
        kind: ImprovementKind,
        builder: Option<PlayerId>,
    ) {
        self.detach_renewable(plot);
        let i = plot.index();
        let b = &mut self.state.board;
        let site = SightImprovement::read(b, plot);
        b.record_mountain_transition(plot, kind.is_some().then_some(kind));
        let before = b.sight_owners(plot);
        b.assign_improvement(
            plot,
            if kind.is_some() {
                builder.unwrap_or(PlayerId::NONE)
            } else {
                PlayerId::NONE
            },
        );
        b.improvement[i] = kind;
        b.improvement_pillaged.remove(i);
        b.annexed_power.retain(|&p| p != plot);
        if kind.is_some() && kind != site.kind {
            // SetImprovementType calls RestoreVisualState for a new type.
            // It updates this layer for all living explorers, even outside
            // sight. Damage, repair and removal do not issue that report.
            let after = SightImprovement::read(b, plot);
            self.deltas.push(Delta::SightImprovementChanged {
                plot,
                before: site,
                after,
                constructed: true,
            });
            for (player, p) in self.state.players.iter_mut() {
                if p.alive && p.discovered.contains(i) && !p.visible.contains(i) {
                    after.remember(&mut p.remembered[i]);
                    self.deltas.push(Delta::FogUpdated { player });
                }
            }
        } else if kind.is_some() {
            self.deltas.improvement_change(b, plot, site);
        }
        self.deltas.plot_sight(plot, before, b.sight_owners(plot));
        // SetImprovementType releases the old owner's sight before destruction.
        if kind.is_none() {
            self.deltas.improvement_change(b, plot, site);
        }
        self.deltas.push(Delta::PlotChanged { plot });
    }

    /// Stock setup convenience. Simulations use the active rules for pillage attribution.
    /// XP2's improvement builder rejects structural damage on impassable
    /// plots. A disaster can still count the attempt against its victim.
    pub fn damage_improvement(&mut self, plot: PlotId) {
        self.damage_improvement_with_rules(c6_rules::stock_rules().0, plot);
    }

    pub fn damage_improvement_with_rules(&mut self, rules: &CompiledRules, plot: PlotId) {
        if !self.state.board.is_impassable(plot) && !self.state.board.is_improvement_pillaged(plot)
        {
            self.change_improvement_damage(rules, plot, true);
        }
    }

    pub fn set_improvement_pillaged(&mut self, plot: PlotId, pillaged: bool) {
        self.change_improvement_damage(c6_rules::stock_rules().0, plot, pillaged);
    }

    fn change_improvement_damage(&mut self, rules: &CompiledRules, plot: PlotId, pillaged: bool) {
        let i = plot.index();
        let site = SightImprovement::read(&self.state.board, plot);
        let active = self.state.board.improvement(plot).filter(|_| !pillaged);
        self.state.board.record_mountain_transition(plot, active);
        if pillaged {
            if !self.state.board.is_improvement_pillaged(plot) {
                self.pillage_incident(rules, plot);
                self.retract_improvement_effects(rules, plot);
            }
            self.detach_renewable(plot);
            self.state.board.improvement_pillaged.insert(i);
            self.state.board.annexed_power.retain(|&p| p != plot);
        } else {
            self.state.board.improvement_pillaged.remove(i);
        }
        self.deltas
            .improvement_change(&self.state.board, plot, site);
        self.deltas.push(Delta::PlotChanged { plot });
    }

    /// OnPlotAnnexed destroys the old improvement modifier owner and
    /// attaches one set for the receiving city, even on a damaged tile.
    pub fn reattach_improvement_power(&mut self, plot: PlotId) {
        self.detach_renewable(plot);
        let board = &mut self.state.board;
        let extra = board.is_improvement_pillaged(plot);
        if board.annexed_power.contains(&plot) == extra {
            return;
        }
        if extra {
            board.annexed_power.push(plot);
        } else {
            board.annexed_power.retain(|&p| p != plot);
        }
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn pillage_building(&mut self, city_id: CityId, kind: BuildingKind) {
        self.pillage_building_with_rules(c6_rules::stock_rules().0, city_id, kind);
    }

    pub fn pillage_building_with_rules(
        &mut self,
        rules: &CompiledRules,
        city_id: CityId,
        kind: BuildingKind,
    ) {
        let city = self.state.cities.get_mut(city_id).expect("live city");
        if city.has_operating_building(kind) {
            let center = city.plot;
            city.pending_renewables
                .retain(|&s| s != RenewableSource::Building(kind));
            city.pillaged_buildings.insert(kind.index());
            self.deltas.push(Delta::CityBuildingsChanged {
                id: city_id,
                owner: city.owner,
            });
            self.pillage_incident(rules, center);
        }
    }

    pub fn remove_city_building(&mut self, id: CityId, kind: BuildingKind) {
        if let Some(city) = self
            .state
            .cities
            .get_mut(id)
            .filter(|c| c.has_building(kind))
        {
            city.venues
                .retain(|&v| v != crate::works::Venue::Building(kind));
        }
        self.clear_building_location(id, kind);
    }

    /// City transfer copies collections before clearing locations. Unlike
    /// RemoveBuilding, SetBuildingLocation(-1) leaves those rows intact.
    pub fn clear_building_location(&mut self, id: CityId, kind: BuildingKind) {
        self.remove_reactors(|r| r.city == id && r.building == kind);
        self.end_assignments(id, Some(kind));
        let Some(city) = self.state.cities.get_mut(id) else {
            return;
        };
        if city.buildings.remove(kind.index()) {
            city.pending_renewables
                .retain(|&s| s != RenewableSource::Building(kind));
            city.building_plots.retain(|&(k, _)| k != kind);
            city.building_eras.retain(|&(id, _)| id != kind);
            city.pillaged_buildings.remove(kind.index());
            city.repair_plots.retain(|&(k, _)| k != kind);
            city.full_cost_repairs.remove(kind.index());
            if city.barrier_repair_credit.is_some_and(|(k, _)| k == kind) {
                city.barrier_repair_credit = None;
            }
            self.deltas.push(Delta::CityBuildingsChanged {
                id,
                owner: city.owner,
            });
        }
    }

    /// A voluntary move replaces the original-capital target for conquest,
    /// unlike choosing a temporary seat after capture.
    pub fn relocate_original_capital(&mut self, owner: PlayerId, to: CityId) {
        let Some(city) = self
            .state
            .cities
            .get(to)
            .filter(|c| c.owner == owner && c.original_owner == owner)
        else {
            return;
        };
        let Some(player) = self.state.players.get_mut(owner) else {
            return;
        };
        let original = player.original_capital;
        player.capital = to;
        player.original_capital = to;
        player.home_continent = Some(self.state.board.continent(city.plot));
        self.deltas.push(Delta::PlayerChanged { player: owner });
        self.edit_city(original, |c| c.is_original_capital = false);
        self.edit_city(to, |c| c.is_original_capital = true);
    }

    pub fn add_city_building(&mut self, city_id: CityId, kind: BuildingKind) {
        let city = self.state.cities.get_mut(city_id).expect("live city");
        let owner = city.owner;
        if !city.has_operating_building(kind) {
            let era = self.state.world_era;
            city.building_eras.retain(|&(id, _)| id != kind);
            if era != c6_rules::Era::Ancient {
                city.building_eras.push((kind, era));
            }
        }
        city.buildings.insert(kind.index());
        city.repair_plots.retain(|&(k, _)| k != kind);
        city.full_cost_repairs.remove(kind.index());
        if city.barrier_repair_credit.is_some_and(|(k, _)| k == kind) {
            city.barrier_repair_credit = None;
        }
        city.pillaged_buildings.remove(kind.index());
        self.deltas
            .push(Delta::CityBuildingsChanged { id: city_id, owner });
    }

    pub fn insert_district(&mut self, mut district: District) -> DistrictId {
        let id = DistrictId::from_index(self.state.districts.slot_count());
        district.id = id;
        let city_id = district.city;
        let constructed = district.completed;
        let plot = district.plot;
        self.deltas
            .push(Delta::SightOriginChanged { plot, before: None });
        let inserted = self.state.districts.insert(district);
        debug_assert_eq!(id, inserted);
        self.state.board.district[plot.index()] = id;
        let owner = {
            let city = self.state.cities.get_mut(city_id).expect("live city");
            city.districts.push(id);
            if constructed {
                self.state
                    .players
                    .get_mut(city.owner)
                    .unwrap()
                    .refresh_specialties(city_id);
            }
            city.owner
        };
        self.state
            .players
            .get_mut(owner)
            .unwrap()
            .attach_district(id);
        self.deltas.push(Delta::DistrictChanged {
            id,
            city: city_id,
            owner,
            plot,
        });
        id
    }

    /// A transfer replaces even completed districts in place. Grants to
    /// specific district instances end with the old site, as on removal.
    pub fn forget_district_grants(&mut self, id: DistrictId) {
        let gp = &self.state.great_people;
        if gp.holy_science == Some(id)
            || gp.extra_air_slot == Some(id)
            || gp.adjacency_tourism.contains(&id)
        {
            self.edit_great_people(|gp| {
                gp.adjacency_tourism.retain(|&site| site != id);
                if gp.holy_science == Some(id) {
                    gp.holy_science = None;
                }
                if gp.extra_air_slot == Some(id) {
                    gp.extra_air_slot = None;
                }
            });
        }
    }

    /// Transfer recreates only surviving districts. Return the tentative
    /// local slots in reverse order and allocate again in city list order
    /// so an unfinished or destroyed site never consumes a vacancy.
    pub fn discard_transferred_districts(&mut self, city: CityId, discarded: &[DistrictId]) {
        if discarded.is_empty() {
            return;
        }
        let c = self.state.cities.get(city).unwrap();
        let p = self.state.players.get_mut(c.owner).unwrap();
        p.detach_city_sites(c);
        for &id in discarded {
            self.remove_district_inner(id, false);
        }
        let c = self.state.cities.get(city).unwrap();
        let p = self.state.players.get_mut(c.owner).unwrap();
        p.attach_city_sites(c);
    }

    /// Remove an old site from all three ownership indexes on transfer.
    pub fn remove_district(&mut self, id: DistrictId) {
        self.remove_district_inner(id, true);
    }

    fn remove_district_inner(&mut self, id: DistrictId, release_slot: bool) {
        let Some(d) = self.state.districts.remove(id) else {
            return;
        };
        self.forget_district_grants(id);
        self.remove_reactors(|r| r.plot == d.plot);
        for site in &mut self.state.board.wonder_sites {
            for link in &mut site.connections {
                if *link == Some(id) {
                    if site.city != d.city
                        && let Some(builder) = self.state.cities.get_mut(site.city)
                    {
                        builder.zoning.retain(|&z| z != id);
                    }
                    *link = None;
                }
            }
        }
        self.destroy_base(Base::Aerodrome(id));
        if self.state.board.district[d.plot.index()] == id {
            self.state.board.district[d.plot.index()] = DistrictId::NONE;
        }
        if let Some(c) = self.state.cities.get_mut(d.city) {
            if release_slot {
                self.state
                    .players
                    .get_mut(c.owner)
                    .unwrap()
                    .detach_district(id);
            }
            let index = c
                .districts
                .iter()
                .position(|&did| did == id)
                .expect("owned district");
            c.districts.remove(index);
            self.state
                .players
                .get_mut(c.owner)
                .unwrap()
                .refresh_specialties(d.city);
            for (before, _) in &mut c.wonder_districts {
                if *before > index {
                    *before -= 1;
                }
            }
            c.zoning.retain(|&did| did != id);
            c.building_plots.retain(|&(_, plot)| plot != d.plot);
            self.deltas.push(Delta::DistrictChanged {
                id,
                city: d.city,
                owner: c.owner,
                plot: d.plot,
            });
        }
        self.deltas.push(Delta::SightOriginChanged {
            plot: d.plot,
            before: Some((&d).into()),
        });
    }

    pub fn edit_district(&mut self, id: DistrictId, f: impl FnOnce(&mut District)) {
        self.change_district(id, f, || c6_rules::stock_rules().0);
    }

    /// A pillage signal uses the current rules to identify occupants of
    /// the primary map layer. Unrelated edits never look up the catalog.
    pub fn damage_district(&mut self, rules: &CompiledRules, id: DistrictId) {
        self.change_district(id, |d| d.pillaged = true, || rules);
    }

    pub fn edit_district_with_rules(
        &mut self,
        rules: &CompiledRules,
        id: DistrictId,
        edit: impl FnOnce(&mut District),
    ) {
        self.change_district(id, edit, || rules);
    }

    fn change_district<'r>(
        &mut self,
        id: DistrictId,
        f: impl FnOnce(&mut District),
        rules: impl FnOnce() -> &'r CompiledRules,
    ) {
        if let Some(d) = self.state.districts.get_mut(id) {
            let city = d.city;
            let plot = d.plot;
            let damaged = d.pillaged;
            let completed = d.completed;
            let before = crate::delta::SightDistrict::from(&*d);
            f(d);
            if before != (&*d).into() {
                self.deltas.push(Delta::SightOriginChanged {
                    plot,
                    before: Some(before),
                });
            }
            if (d.pillaged != damaged || (d.completed && !completed))
                && let Some(c) = self.state.cities.get(city)
            {
                self.state
                    .players
                    .get_mut(c.owner)
                    .unwrap()
                    .refresh_specialties(city);
            }
            if d.pillaged && !damaged {
                self.pillage_incident(rules(), plot);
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

    /// Re-run placement before restoring the old city's purchased plots.
    /// The influence contest must see vacant land without the old districts
    /// or improvements. Restoration itself never earns an annexation.
    pub fn rebuild_territory(&mut self, id: CityId, place: impl FnOnce(&mut Self)) {
        let Some(city) = self.state.cities.get_mut(id) else {
            return;
        };
        let owner = city.owner;
        let center = city.plot;
        let old = std::mem::replace(&mut city.territory, vec![center]);
        city.plots_acquired = 0;
        let b = &mut self.state.board;
        let mut sites = Vec::with_capacity(old.len());
        for p in old {
            if p == center {
                continue;
            }
            let i = p.index();
            sites.push((
                p,
                b.district[i],
                b.wonder[i],
                b.improvement[i],
                b.improvement_owner[i],
                b.is_improvement_pillaged(p),
            ));
            b.owner[i] = PlayerId::NONE;
            b.city_owner[i] = CityId::NONE;
            b.district[i] = DistrictId::NONE;
            // Placement assigns the first citizens before CopyBuildings
            // restores inherited wonders. Hide their effects along with
            // the markers, keeping the world construction lock intact.
            if let Some(kind) = b.wonder(p) {
                self.state.wonders_built[kind.index()] = WonderStatus::Destroyed;
            }
            b.wonder[i] = WonderKind::NONE;
            let site = SightImprovement::read(b, p);
            b.improvement[i] = ImprovementKind::NONE;
            b.improvement_owner[i] = PlayerId::NONE;
            b.improvement_pillaged.remove(i);
            self.deltas.improvement_change(b, p, site);
        }
        place(self);
        let city = self.state.cities.get_mut(id).unwrap();
        let b = &mut self.state.board;
        for (p, district, wonder, improvement, builder, pillaged) in sites {
            let i = p.index();
            let before = b.sight_owners(p);
            if b.city_owner(p) != Some(id) {
                city.territory.push(p);
                b.owner[i] = owner;
                b.city_owner[i] = id;
            }
            b.district[i] = district;
            b.wonder[i] = wonder;
            if let Some(kind) = b.wonder(p) {
                self.state.wonders_built[kind.index()] = WonderStatus::Standing(id);
            }
            let site = SightImprovement::read(b, p);
            b.improvement[i] = improvement;
            b.improvement_owner[i] = builder;
            if pillaged {
                b.improvement_pillaged.insert(i);
            }
            self.deltas.improvement_change(b, p, site);
            self.deltas.plot_sight(p, before, b.sight_owners(p));
            self.deltas.push(Delta::PlotChanged { plot: p });
        }
        self.deltas.push(Delta::CityTerritoryChanged { id, owner });
    }

    /// Move the territorial indexes together. The caller resolves any
    /// unfinished construction and improvement eligibility.
    pub fn transfer_territory(&mut self, new_city: CityId, plot: PlotId) {
        let Some(destination) = self.state.cities.get(new_city) else {
            return;
        };
        // A new center is placed directly, without Culture::AnnexPlot.
        let annex = destination.plot != plot;
        if let Some(old) = self.state.board.city_owner(plot) {
            if old == new_city {
                return;
            }
            if let Some(c) = self.state.cities.get_mut(old) {
                if annex {
                    c.plots_acquired -= 1;
                }
                c.pending_renewables
                    .retain(|&s| s != RenewableSource::Improvement(plot));
                c.territory.retain(|&p| p != plot);
                c.worked_plots.retain(|&p| p != plot);
                c.locked_plots.retain(|&p| p != plot);
                self.deltas.push(Delta::CityTerritoryChanged {
                    id: old,
                    owner: c.owner,
                });
            }
        }
        self.claim_plot_for_city(new_city, plot);
        // XP2 attributes a park to the owner of its southern base tile.
        for park in &mut self.state.parks {
            if park.plots[3] == plot {
                park.city = new_city;
            }
        }
    }

    pub fn place_wonder_site(&mut self, site: crate::WonderSite) {
        debug_assert!(!self.state.board.has_structure(site.plot));
        if let Some(d) = self
            .state
            .board
            .damaged_wonders
            .iter_mut()
            .find(|d| d.kind == site.kind)
        {
            d.construction_plot = Some(site.plot);
        }
        // SetWonderType creates a complete internal district before
        // construction of the wonder building begins.
        if let Some(c) = self.state.cities.get_mut(site.city) {
            c.wonder_districts.push((c.districts.len(), site.plot));
            let owner = self.state.players.get_mut(c.owner).unwrap();
            owner.attach_wonder(site.plot);
            owner.refresh_specialties(site.city);
        }
        self.state.board.wonder_sites.push(site);
        self.deltas.push(Delta::PlotChanged { plot: site.plot });
    }

    pub fn take_wonder_site(&mut self, plot: PlotId) -> Option<crate::WonderSite> {
        let site = self.clear_wonder_marker(plot)?;
        if let Some(c) = self.state.cities.get_mut(site.city) {
            c.wonder_districts.retain(|&(_, p)| p != plot);
            let owner = self.state.players.get_mut(c.owner).unwrap();
            owner.detach_wonder(plot);
            owner.refresh_specialties(site.city);
        }
        Some(site)
    }

    fn clear_wonder_marker(&mut self, plot: PlotId) -> Option<crate::WonderSite> {
        let sites = &mut self.state.board.wonder_sites;
        let i = sites.iter().position(|s| s.plot == plot)?;
        self.deltas.push(Delta::PlotChanged { plot });
        let site = sites.swap_remove(i);
        if let Some(d) = self
            .state
            .board
            .damaged_wonders
            .iter_mut()
            .find(|d| d.construction_plot == Some(plot))
        {
            d.construction_plot = None;
        }
        Some(site)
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
                    if self.state.districts.get(id).is_some_and(|d| d.city == city) {
                        self.remove_district(id);
                    } else {
                        self.edit_district(id, |d| {
                            d.suspended_progress = 0;
                            d.suspended_fraction = 0;
                        });
                    }
                }
            }
        }
    }

    /// The building and its works survive. Only the building is damaged,
    /// never the internal district used by adjacency and appeal.
    pub fn set_wonder_pillaged(&mut self, plot: PlotId, damaged: bool) {
        self.set_wonder_pillaged_with_rules(c6_rules::stock_rules().0, plot, damaged);
    }

    pub fn set_wonder_pillaged_with_rules(
        &mut self,
        rules: &CompiledRules,
        plot: PlotId,
        damaged: bool,
    ) {
        let Some(kind) = self.state.board.wonder(plot) else {
            return;
        };
        let Some(id) = self.state.wonder_city(kind) else {
            return;
        };
        let Some(c) = self.state.cities.get(id) else {
            return;
        };
        let owner = c.owner;
        let was_damaged = self.state.board.wonder_pillaged(kind);
        self.state.board.clear_wonder_damage(kind);
        if damaged {
            self.state
                .board
                .damaged_wonders
                .push(crate::board::WonderDamage {
                    kind,
                    credited: false,
                    construction_plot: None,
                });
            if !was_damaged {
                self.pillage_incident(rules, c.plot);
            }
        }
        self.deltas.push(Delta::CityBuildingsChanged { id, owner });
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn destroy_wonder(&mut self, plot: PlotId) {
        let Some(kind) = self.state.board.wonder(plot) else {
            return;
        };
        let Some(id) = self.state.wonder_city(kind) else {
            return;
        };
        let Some(city) = self.state.cities.get_mut(id) else {
            return;
        };
        self.state.board.clear_wonder_damage(kind);
        self.state.wonders_built[kind.index()] = WonderStatus::Destroyed;
        self.state.board.wonder[plot.index()] = WonderKind::NONE;
        let venue = crate::works::Venue::Wonder(kind);
        city.venues.retain(|&v| v != venue);
        city.wonder_districts.retain(|&(_, p)| p != plot);
        let owner = self.state.players.get_mut(city.owner).unwrap();
        owner.detach_wonder(plot);
        owner.refresh_specialties(id);
        self.deltas.push(Delta::CityBuildingsChanged {
            id,
            owner: city.owner,
        });
        self.deltas.push(Delta::PlotChanged { plot });
        self.edit_works(id, |works| works.retain(|work| work.slot.venue != venue));
    }

    pub fn complete_wonder(&mut self, kind: WonderKind, city_id: CityId, plot: PlotId) {
        // Finishing a placed site retains its district position. Direct
        // grants that never had a construction site append one now.
        if self.clear_wonder_marker(plot).is_none()
            && let Some(c) = self.state.cities.get_mut(city_id)
            && !c.wonder_districts.iter().any(|&(_, p)| p == plot)
        {
            c.wonder_districts.push((c.districts.len(), plot));
            let owner = self.state.players.get_mut(c.owner).unwrap();
            owner.attach_wonder(plot);
            owner.refresh_specialties(city_id);
        }
        self.state.wonders_built[kind.index()] = WonderStatus::Standing(city_id);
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
