//! Building, district and wonder mutations with board and city membership updates.
use super::{Base, District, SightImprovement, WonderStatus, WorldMut};
use crate::state::governors::RenewableSource;
use crate::visibility::units::geometry::{Previous, preserve};
use c6_core::{
    BuildingKind, CityId, DistrictId, EntityId, ImprovementKind, PlayerId, PlotId, WonderKind,
};

fn clear_repair(city: &mut crate::state::City, kind: BuildingKind) {
    city.pillaged_buildings.remove(kind.index());
    city.repair_plots.retain(|&(k, _)| k != kind);
    city.full_cost_repairs.remove(kind.index());
    if city.barrier_repair_credit.is_some_and(|(k, _)| k == kind) {
        city.barrier_repair_credit = None;
    }
}

impl WorldMut<'_> {
    fn structure_changed(&mut self, city: CityId) {
        if let Some(c) = self.state.cities.get(city) {
            let owner = c.owner;
            self.state.changed(super::Change::City(city));
            self.state.changed(super::Change::Player(owner));
        }
    }
    pub fn create_relic(
        &mut self,
        slot: crate::state::works::Slot,
        index: u8,
        creator: c6_core::UnitId,
        source: crate::state::works::RelicSource,
    ) {
        self.operation(|this| {
            let origin = this.state.cities.get(slot.city).unwrap().owner;
            let turn = this.state.turn();
            this.state.relic_history.push(crate::state::works::Relic {
                index,
                origin,
                turn,
                source,
            });
            this.edit_works(slot.city, |works| {
                // GetFreeSlot returns a row-relative index. AddGreatWorkToSlot
                // writes that index in the first row even after a Palace rebuild.
                works.retain(|w| w.slot != slot);
                works.push(crate::state::works::Work {
                    authorship: None,
                    kind: c6_rules::WorkKind::Relic,
                    relic: Some(index),
                    artifact: None,
                    creator,
                    slot,
                    movable_on: turn,
                })
            });
        })
    }

    /// Adjust the stored build allowance. Great People keep their
    /// independent action counter in Unit::charges and bypass this path.
    pub fn change_build_charges(&mut self, unit: c6_core::UnitId, amount: i32) -> u8 {
        self.operation(|this| {
            let previous = this.state.units.get(unit).unwrap().charges;
            if amount == 0 {
                return previous;
            }
            let remaining = i32::from(previous).saturating_add(amount).clamp(0, 255) as u8;
            this.edit_unit(unit, |u| u.charges = remaining);
            remaining
        })
    }

    /// Rules::Cities::MarkAdjacentCitiesNavigable applies to existing
    /// cities of any owner. Repair only restores the canal's own domain.
    pub fn mark_adjacent_cities_navigable(&mut self, canal: PlotId) {
        self.operation(|this| {
            for plot in this
                .state
                .board
                .geometry()
                .neighbors_raw(canal)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if this.state.city_at_plot(plot).is_some()
                    && !this.state.board.center_sea_access(plot)
                {
                    this.state.board.canal_centers.push(plot);
                    this.plot_changed(plot, true);
                }
            }
        })
    }

    // XP2 resolves holy cities at their founding coordinates. Preserve the
    // immutable founding moment across razes and bind only the new city ID.
    pub(super) fn restore_holy_city(&mut self, plot: PlotId, city: CityId) {
        for (id, faith) in self.state.religions.iter_mut() {
            if faith.holy_city.is_none()
                && self.state.history.contains(&(
                    faith.founder,
                    crate::state::MomentKey::ReligionFounded(id, plot),
                ))
            {
                faith.holy_city = city;
            }
        }
    }

    pub(super) fn clear_holy_city(&mut self, city: CityId) {
        for (_, faith) in self.state.religions.iter_mut() {
            if faith.holy_city == city {
                faith.holy_city = CityId::NONE;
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
        }
    }

    pub(super) fn remove_reactors(
        &mut self,
        remove: impl Fn(&crate::state::disasters::Reactor) -> bool,
    ) {
        let reactors = &mut self.state.climate.disasters.reactors;
        reactors.retain(|r| !remove(r));
    }

    pub fn set_improvement(&mut self, plot: PlotId, kind: ImprovementKind) {
        self.operation(|this| {
            this.set_improvement_by(plot, kind, this.state.board.owner(plot));
        })
    }

    // Pillage, destruction and replacement all withdraw active modifiers.
    // A damaged site can still have a power source after annexation.
    fn retract_improvement_effects(&mut self, plot: PlotId) {
        self.operation(|this| {
            let rules = this.rules;
            let b = &this.state.board;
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
                    && this
                        .state
                        .cities
                        .get(city)
                        .is_some_and(|c| !c.pending_power_changes.is_empty())
                {
                    this.edit_city(city, |c| c.refresh_power_demand(rules));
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
                    Some(Growth) => this.edit_city(city, |c| c.growth_rounding_q8 -= 1),
                    Some(Military) => this.edit_city(city, |c| c.industry_rounding.military -= 1),
                    Some(Civilian) => this.edit_city(city, |c| c.industry_rounding.civilian -= 1),
                    _ => {}
                }
            }
        })
    }

    pub fn remove_improvement(&mut self, plot: PlotId) {
        self.operation(|this| {
            this.retract_improvement_effects(plot);
            this.set_improvement(plot, ImprovementKind::NONE);
        })
    }

    pub fn build_improvement(
        &mut self,
        plot: PlotId,
        kind: ImprovementKind,
        builder: Option<PlayerId>,
    ) {
        self.operation(|this| {
            if this.state.board.improvement(plot) != Some(kind) {
                this.retract_improvement_effects(plot);
            }
            this.set_improvement_by(plot, kind, builder);
        })
    }

    fn detach_renewable(&mut self, plot: PlotId) {
        self.operation(|this| {
            if let Some(city) = this.state.board.city_owner(plot)
                && this
                    .state
                    .cities
                    .get(city)
                    .is_some_and(|c| !c.pending_renewables.is_empty())
            {
                this.edit_city(city, |c| {
                    c.pending_renewables
                        .retain(|&s| s != RenewableSource::Improvement(plot))
                });
            }
        })
    }

    pub fn set_improvement_by(
        &mut self,
        plot: PlotId,
        kind: ImprovementKind,
        builder: Option<PlayerId>,
    ) {
        self.operation(|this| {
            this.detach_renewable(plot);
            let i = plot.index();
            let b = &mut this.state.board;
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

                for (_, p) in this.state.players.iter_mut() {
                    if p.alive && p.discovered.contains(i) && !p.visible.contains(i) {
                        after.remember(&mut p.remembered[i]);
                    }
                }
            }
            let after = b.sight_owners(plot);
            this.plot_sight(plot, before, after);
            // SetImprovementType releases the old owner's sight before destruction.
            this.plot_changed(plot, true);
        })
    }

    /// XP2's improvement builder rejects structural damage on impassable
    /// plots. A disaster can still count the attempt against its victim.
    pub fn damage_improvement(&mut self, plot: PlotId) {
        self.operation(|this| {
            if !this.state.board.is_impassable(plot)
                && !this.state.board.is_improvement_pillaged(plot)
            {
                this.set_improvement_pillaged(plot, true);
            }
        })
    }

    pub fn set_improvement_pillaged(&mut self, plot: PlotId, pillaged: bool) {
        self.operation(|this| {
            let i = plot.index();
            let active = this.state.board.improvement(plot).filter(|_| !pillaged);
            this.state.board.record_mountain_transition(plot, active);
            if pillaged {
                if !this.state.board.is_improvement_pillaged(plot) {
                    this.pillage_incident(plot);
                    this.retract_improvement_effects(plot);
                }
                this.detach_renewable(plot);
                this.state.board.improvement_pillaged.insert(i);
                this.state.board.annexed_power.retain(|&p| p != plot);
            } else {
                this.state.board.improvement_pillaged.remove(i);
            }

            this.plot_changed(plot, true);
        })
    }

    /// OnPlotAnnexed destroys the old improvement modifier owner and
    /// attaches one set for the receiving city, even on a damaged tile.
    pub fn reattach_improvement_power(&mut self, plot: PlotId) {
        self.operation(|this| {
            this.detach_renewable(plot);
            let board = &mut this.state.board;
            let extra = board.is_improvement_pillaged(plot);
            if board.annexed_power.contains(&plot) == extra {
                return;
            }
            if extra {
                board.annexed_power.push(plot);
            } else {
                board.annexed_power.retain(|&p| p != plot);
            }
            this.plot_changed(plot, true);
        })
    }

    pub fn pillage_building(&mut self, city_id: CityId, kind: BuildingKind) {
        self.operation(|this| {
            this.structure_changed(city_id);
            let city = this.state.cities.get_mut(city_id).expect("live city");
            if city.has_operating_building(kind) {
                let center = city.plot;
                city.pending_renewables
                    .retain(|&s| s != RenewableSource::Building(kind));
                // SetBuildingPercentComplete overwrites any pre-purchase balance.
                city.suspended
                    .retain(|o| o.item != crate::state::ProductionItem::Building(kind));
                city.pillaged_buildings.insert(kind.index());
                this.runtime.changes.supply_changed = true;
                this.pillage_incident(center);
            }
        })
    }

    pub fn remove_city_building(&mut self, id: CityId, kind: BuildingKind) {
        self.operation(|this| {
            this.structure_changed(id);
            if let Some(city) = this
                .state
                .cities
                .get_mut(id)
                .filter(|c| c.has_building(kind))
            {
                city.venues
                    .retain(|&v| v != crate::state::works::Venue::Building(kind));
            }
            this.clear_building_location(id, kind);
        })
    }

    /// City transfer copies collections before clearing locations. Unlike
    /// RemoveBuilding, SetBuildingLocation(-1) leaves those rows intact.
    pub fn clear_building_location(&mut self, id: CityId, kind: BuildingKind) {
        self.operation(|this| {
            this.structure_changed(id);
            this.remove_reactors(|r| r.city == id && r.building == kind);
            this.end_assignments(id, Some(kind));
            let Some(city) = this.state.cities.get_mut(id) else {
                return;
            };
            if city.buildings.remove(kind.index()) {
                city.pending_renewables
                    .retain(|&s| s != RenewableSource::Building(kind));
                city.building_plots.retain(|&(k, _)| k != kind);
                city.building_eras.retain(|&(id, _)| id != kind);
                clear_repair(city, kind);
                this.runtime.changes.supply_changed = true;
            }
        })
    }

    /// A voluntary move replaces the original-capital target for conquest,
    /// unlike choosing a temporary seat after capture.
    pub fn relocate_original_capital(&mut self, owner: PlayerId, to: CityId) {
        self.operation(|this| {
            let Some(city) = this
                .state
                .cities
                .get(to)
                .filter(|c| c.owner == owner && c.original_owner == owner)
            else {
                return;
            };
            let Some(player) = this.state.players.get_mut(owner) else {
                return;
            };
            let original = player.original_capital;
            player.facts.capital = to;
            player.original_capital = to;
            player.home_continent = Some(this.state.board.continent(city.plot));
            this.state.changed(super::Change::Player(owner));
            this.edit_city(original, |c| c.is_original_capital = false);
            this.edit_city(to, |c| c.is_original_capital = true);
        })
    }

    pub fn add_city_building(&mut self, city_id: CityId, kind: BuildingKind) {
        self.operation(|this| {
            this.structure_changed(city_id);
            let city = this.state.cities.get_mut(city_id).expect("live city");
            if !city.has_operating_building(kind) {
                let era = this.state.world_era;
                city.building_eras.retain(|&(id, _)| id != kind);
                if era != c6_rules::Era::Ancient {
                    city.building_eras.push((kind, era));
                }
            }
            city.buildings.insert(kind.index());
            clear_repair(city, kind);
            this.runtime.changes.supply_changed = true;
        })
    }

    pub fn insert_district(&mut self, mut district: District) -> DistrictId {
        self.operation(|this| {
            let id = DistrictId::from_index(this.state.districts.slot_count());
            district.id = id;
            let city_id = district.city;
            this.state.changed(super::Change::City(city_id));
            let constructed = district.completed;
            let plot = district.plot;

            let inserted = this.state.districts.insert(district);
            debug_assert_eq!(id, inserted);
            this.state.board.district[plot.index()] = id;
            let owner = {
                let city = this.state.cities.get_mut(city_id).expect("live city");
                city.districts.push(id);
                if constructed {
                    this.state
                        .players
                        .get_mut(city.owner)
                        .unwrap()
                        .refresh_specialties(city_id);
                }
                city.owner
            };
            this.state
                .players
                .get_mut(owner)
                .unwrap()
                .attach_district(id);
            preserve(this, Previous::District(plot, None));
            this.plot_changed(plot, true);
            id
        })
    }

    /// A transfer replaces even completed districts in place. Grants to
    /// specific district instances end with the old site, as on removal.
    pub fn forget_district_grants(&mut self, id: DistrictId) {
        let gp = &self.state.great_people;
        if gp.holy_science == Some(id)
            || gp.extra_air_slot == Some(id)
            || gp.adjacency_tourism.contains(&id)
        {
            {
                let gp = self.great_people_mut();
                gp.adjacency_tourism.retain(|&site| site != id);
                if gp.holy_science == Some(id) {
                    gp.holy_science = None;
                }
                if gp.extra_air_slot == Some(id) {
                    gp.extra_air_slot = None;
                }
            };
        }
    }

    /// Transfer recreates only surviving districts. Return the tentative
    /// local slots in reverse order and allocate again in city list order
    /// so an unfinished or destroyed site never consumes a vacancy.
    pub fn discard_transferred_districts(&mut self, city: CityId, discarded: &[DistrictId]) {
        self.operation(|this| {
            if discarded.is_empty() {
                return;
            }
            let c = this.state.cities.get(city).unwrap();
            let p = this.state.players.get_mut(c.owner).unwrap();
            p.detach_city_sites(c);
            for &id in discarded {
                this.remove_district_inner(id, false);
            }
            let c = this.state.cities.get(city).unwrap();
            let p = this.state.players.get_mut(c.owner).unwrap();
            p.attach_city_sites(c);
        })
    }

    /// Remove an old site from all three ownership indexes on transfer.
    pub fn remove_district(&mut self, id: DistrictId) {
        self.remove_district_inner(id, true);
    }

    fn remove_district_inner(&mut self, id: DistrictId, release_slot: bool) {
        self.operation(|this| {
            let Some(d) = this.state.districts.remove(id) else {
                return;
            };
            this.state.changed(super::Change::City(d.city));
            this.forget_district_grants(id);
            this.remove_reactors(|r| r.plot == d.plot);
            for site in &mut this.state.board.wonder_sites {
                for link in &mut site.connections {
                    if *link == Some(id) {
                        if site.city != d.city
                            && let Some(builder) = this.state.cities.get_mut(site.city)
                        {
                            builder.zoning.retain(|&z| z != id);
                        }
                        *link = None;
                    }
                }
            }
            this.destroy_base(Base::Aerodrome(id));
            if this.state.board.district[d.plot.index()] == id {
                this.state.board.district[d.plot.index()] = DistrictId::NONE;
            }
            if let Some(c) = this.state.cities.get_mut(d.city) {
                if release_slot {
                    this.state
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
                this.state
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
            }
            preserve(this, Previous::District(d.plot, Some((&d).into())));
            this.plot_changed(d.plot, true);
        })
    }

    pub fn edit_district(&mut self, id: DistrictId, f: impl FnOnce(&mut District)) {
        self.operation(|this| {
            if let Some(d) = this.state.districts.get(id) {
                this.state.changed(super::Change::City(d.city));
            }
            if let Some(d) = this.state.districts.get_mut(id) {
                let city = d.city;
                let plot = d.plot;
                let damaged = d.pillaged;
                let completed = d.completed;
                let before = crate::state::reports::SightDistrict::from(&*d);
                f(d);
                let changed = before != (&*d).into();
                if (d.pillaged != damaged || (d.completed && !completed))
                    && let Some(c) = this.state.cities.get(city)
                {
                    this.state
                        .players
                        .get_mut(c.owner)
                        .unwrap()
                        .refresh_specialties(city);
                }
                if d.pillaged && !damaged {
                    this.pillage_incident(plot);
                }
                if changed {
                    preserve(this, Previous::District(plot, Some(before)));
                }
                this.plot_changed(plot, true);
            }
        })
    }

    /// Re-run placement before restoring the old city's purchased plots.
    /// The influence contest must see vacant land without the old districts
    /// or improvements. Restoration itself never earns an annexation.
    pub fn rebuild_territory(&mut self, id: CityId, place: impl FnOnce(&mut Self)) {
        self.operation(|this| {
            let Some(city) = this.state.cities.get_mut(id) else {
                return;
            };
            let owner = city.owner;
            let center = city.plot;
            let old = std::mem::replace(&mut city.territory, vec![center]);
            city.plots_acquired = 0;
            let b = &mut this.state.board;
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
                    this.state.wonders_built[kind.index()] = WonderStatus::Destroyed;
                }
                b.wonder[i] = WonderKind::NONE;
                b.improvement[i] = ImprovementKind::NONE;
                b.improvement_owner[i] = PlayerId::NONE;
                b.improvement_pillaged.remove(i);
            }
            place(this);
            for (p, district, wonder, improvement, builder, pillaged) in sites {
                let city = this.state.cities.get_mut(id).unwrap();
                let b = &mut this.state.board;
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
                    this.state.wonders_built[kind.index()] = WonderStatus::Standing(id);
                }
                b.improvement[i] = improvement;
                b.improvement_owner[i] = builder;
                if pillaged {
                    b.improvement_pillaged.insert(i);
                }

                let after = b.sight_owners(p);
                this.plot_sight(p, before, after);
                this.plot_changed(p, true);
            }
            this.runtime.changes.supply_changed = true;
        })
    }

    /// Move the territorial indexes together. The caller resolves any
    /// unfinished construction and improvement eligibility.
    pub fn transfer_territory(&mut self, new_city: CityId, plot: PlotId) {
        self.operation(|this| {
            let Some(destination) = this.state.cities.get(new_city) else {
                return;
            };
            // A new center is placed directly, without Culture::AnnexPlot.
            let annex = destination.plot != plot;
            if let Some(old) = this.state.board.city_owner(plot) {
                if old == new_city {
                    return;
                }
                if let Some(c) = this.state.cities.get_mut(old) {
                    if annex {
                        c.plots_acquired -= 1;
                    }
                    c.pending_renewables
                        .retain(|&s| s != RenewableSource::Improvement(plot));
                    c.territory.retain(|&p| p != plot);
                    c.worked_plots.retain(|&p| p != plot);
                    c.locked_plots.retain(|&p| p != plot);
                    this.runtime.changes.supply_changed = true;
                }
            }
            this.claim_plot_for_city(new_city, plot);
            // XP2 attributes a park to the owner of its southern base tile.
            for park in &mut this.state.parks {
                if park.plots[3] == plot {
                    park.city = new_city;
                }
            }
        })
    }

    pub fn place_wonder_site(&mut self, site: crate::state::WonderSite) {
        self.operation(|this| {
            debug_assert!(!this.state.board.has_structure(site.plot));
            if let Some(d) = this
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
            if let Some(c) = this.state.cities.get_mut(site.city) {
                c.wonder_districts.push((c.districts.len(), site.plot));
                let owner = this.state.players.get_mut(c.owner).unwrap();
                owner.attach_wonder(site.plot);
                owner.refresh_specialties(site.city);
            }
            this.state.board.wonder_sites.push(site);
            this.plot_changed(site.plot, true);
        })
    }

    pub fn take_wonder_site(&mut self, plot: PlotId) -> Option<crate::state::WonderSite> {
        self.operation(|this| {
            let site = this.clear_wonder_marker(plot)?;
            if let Some(c) = this.state.cities.get_mut(site.city) {
                c.wonder_districts.retain(|&(_, p)| p != plot);
                let owner = this.state.players.get_mut(c.owner).unwrap();
                owner.detach_wonder(plot);
                owner.refresh_specialties(site.city);
            }
            Some(site)
        })
    }

    fn clear_wonder_marker(&mut self, plot: PlotId) -> Option<crate::state::WonderSite> {
        self.operation(|this| {
            let sites = &mut this.state.board.wonder_sites;
            let i = sites.iter().position(|s| s.plot == plot)?;
            let site = sites.swap_remove(i);
            this.plot_changed(plot, true);
            if let Some(d) = this
                .state
                .board
                .damaged_wonders
                .iter_mut()
                .find(|d| d.construction_plot == Some(plot))
            {
                d.construction_plot = None;
            }
            Some(site)
        })
    }

    pub(super) fn discard_city_sites(&mut self, city: CityId) {
        self.operation(|this| {
            while let Some(plot) = this
                .state
                .board
                .wonder_sites
                .iter()
                .find(|s| s.city == city)
                .map(|s| s.plot)
            {
                if let Some(site) = this.take_wonder_site(plot) {
                    for id in site.connections.into_iter().flatten() {
                        if this.state.districts.get(id).is_some_and(|d| d.city == city) {
                            this.remove_district(id);
                        } else {
                            this.edit_district(id, |d| {
                                d.suspended_progress = 0;
                                d.suspended_fraction = 0;
                            });
                        }
                    }
                }
            }
        })
    }

    /// The building and its works survive. Only the building is damaged,
    /// never the internal district used by adjacency and appeal.
    pub fn set_wonder_pillaged(&mut self, plot: PlotId, damaged: bool) {
        self.operation(|this| {
            let Some(kind) = this.state.board.wonder(plot) else {
                return;
            };
            let Some(id) = this.state.wonder_city(kind) else {
                return;
            };
            this.structure_changed(id);
            let Some(c) = this.state.cities.get(id) else {
                return;
            };
            let was_damaged = this.state.board.wonder_pillaged(kind);
            this.state.board.clear_wonder_damage(kind);
            if damaged {
                this.state
                    .board
                    .damaged_wonders
                    .push(crate::state::board::WonderDamage {
                        kind,
                        credited: false,
                        construction_plot: None,
                    });
                if !was_damaged {
                    this.pillage_incident(c.plot);
                }
            }
            this.runtime.changes.supply_changed = true;
            this.plot_changed(plot, true);
        })
    }

    pub fn destroy_wonder(&mut self, plot: PlotId) {
        self.operation(|this| {
            let Some(kind) = this.state.board.wonder(plot) else {
                return;
            };
            let Some(id) = this.state.wonder_city(kind) else {
                return;
            };
            this.structure_changed(id);
            let Some(city) = this.state.cities.get_mut(id) else {
                return;
            };
            this.state.board.clear_wonder_damage(kind);
            this.state.wonders_built[kind.index()] = WonderStatus::Destroyed;
            this.state.board.wonder[plot.index()] = WonderKind::NONE;
            let venue = crate::state::works::Venue::Wonder(kind);
            city.venues.retain(|&v| v != venue);
            city.wonder_districts.retain(|&(_, p)| p != plot);
            let owner = this.state.players.get_mut(city.owner).unwrap();
            owner.detach_wonder(plot);
            owner.refresh_specialties(id);
            this.runtime.changes.supply_changed = true;
            this.plot_changed(plot, true);
            this.edit_works(id, |works| works.retain(|work| work.slot.venue != venue));
        })
    }

    pub fn complete_wonder(&mut self, kind: WonderKind, city_id: CityId, plot: PlotId) {
        self.operation(|this| {
            this.structure_changed(city_id);
            // Finishing a placed site retains its district position. Direct
            // grants that never had a construction site append one now.
            if this.clear_wonder_marker(plot).is_none()
                && let Some(c) = this.state.cities.get_mut(city_id)
                && !c.wonder_districts.iter().any(|&(_, p)| p == plot)
            {
                c.wonder_districts.push((c.districts.len(), plot));
                let owner = this.state.players.get_mut(c.owner).unwrap();
                owner.attach_wonder(plot);
                owner.refresh_specialties(city_id);
            }
            this.state.wonders_built[kind.index()] = WonderStatus::Standing(city_id);
            this.state.board.wonder[plot.index()] = kind;
            this.runtime.changes.supply_changed = true;
            this.plot_changed(plot, true);
        })
    }
}
