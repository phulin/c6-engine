//! Building, district and wonder mutations with board and city membership updates.
use super::{Base, District, SightImprovement, WonderStatus, WorldMut};
use crate::state::governors::RenewableSource;
use crate::visibility::units::geometry::{Edit, preserve};
use c6_core::{
    BuildingKind, CityId, DistrictId, DistrictKind, EntityId, ImprovementKind, PlayerId, PlotId,
    WonderKind,
};
use c6_rules::modifier::CityChange;

pub(crate) struct InheritedPlot {
    plot: PlotId,
    district: DistrictId,
    wonder: WonderKind,
    improvement: ImprovementKind,
    builder: PlayerId,
    pillaged: bool,
}

fn clear_repair(city: &mut crate::state::City, kind: BuildingKind) {
    city.pillaged_buildings.remove(kind.index());
    city.regranted_trade_slots.remove(kind.index());
    city.repair_plots.retain(|&(k, _)| k != kind);
    city.full_cost_repairs.remove(kind.index());
    if city.barrier_repair_credit.is_some_and(|(k, _)| k == kind) {
        city.barrier_repair_credit = None;
    }
}

impl WorldMut<'_> {
    pub(super) fn building_changed(&mut self, city: CityId, kind: BuildingKind) {
        use c6_rules::{Channel, DistrictRole, TargetKind};
        let Some(c) = self.state.cities.get(city) else {
            return;
        };
        let owner = c.owner;
        let b = &mut self.state.board;
        b.pre_flood_effects.retain(|&(p, k)| {
            k != c6_rules::ModifierSource::Building(kind) || b.city_owner[p.index()] != city
        });
        let def = self.state.rules().building(kind);
        let district = self.state.rules().district(def.district);
        if !def.empire_modifiers.is_empty() {
            self.empire_effects_changed(owner, CityChange::EmpireBuilding(kind));
            self.state
                .city_effects_changed(&[city], CityChange::Building(kind));
            self.empire_income(owner);
            self.state.player_trade(owner);
        } else {
            if def.modifiers.iter().any(|m| m.target == TargetKind::Player) {
                self.state
                    .player_effects_changed(owner, CityChange::EmpireBuilding(kind));
            }
            self.state
                .city_effects_changed(&[city], CityChange::Building(kind));
            // Stadium and Preserve buildings supply bonuses across city borders.
            if def.modifiers.iter().any(|m| {
                m.target == TargetKind::Plot
                    || matches!(m.channel, Channel::Appeal | Channel::FeatureAppeal)
            }) || kind == BuildingKind::Stadium
                || district
                    .adjacent_appeal_yields
                    .iter()
                    .any(|row| row.building == kind)
            {
                self.state.owned_yields(&[city]);
            } else {
                if def.citizen_slots != 0 || def.citizen_yields != c6_core::Yields::ZERO {
                    // Include the old site when a building moves or disappears.
                    let sites: Vec<_> = self
                        .state
                        .cities
                        .get(city)
                        .unwrap()
                        .districts
                        .iter()
                        .filter_map(|&id| self.state.districts.get(id))
                        .filter(|d| self.state.rules().district(d.kind).role == district.role)
                        .map(|d| d.plot)
                        .collect();
                    self.state.tile_output(&sites);
                }
                self.state.building_income(city, kind);
            }
            if district.role == DistrictRole::HolySite
                || def.modifiers.iter().any(|m| {
                    matches!(
                        m.channel,
                        Channel::TradeReceived
                            | Channel::TradeSent
                            | Channel::TradeToDestination
                            | Channel::TradeToOrigin
                    )
                })
            {
                self.state.refresh_city_trade(city);
            }
        }
        if def.regional.is_some() {
            self.state.regional_source(city);
        } else if def.power_demand > 0
            || def
                .modifiers
                .iter()
                .any(|m| m.channel == Channel::CityPower)
        {
            self.state.regional_power(city);
        }
    }

    pub(super) fn district_site_changed(&mut self, city: CityId, plot: PlotId, kind: DistrictKind) {
        self.state.board.initialize_appeal(plot, 1);
        self.state
            .city_effects_changed(&[city], CityChange::District(kind));
        let r = self.rules();
        let old = r.district(kind);
        let current = self
            .board()
            .district(plot)
            .and_then(|id| self.state.districts().get(id))
            .map_or(old, |d| r.district(d.kind));
        // Only a change to the host can move a regional building's footprint.
        if self.cities().get(city).is_some_and(|c| {
            c.buildings.iter_ones().any(|i| {
                let b = &r.buildings[i];
                b.regional.is_some()
                    && [old, current]
                        .iter()
                        .any(|d| d.kind == b.district || d.replaces == Some(b.district))
            })
        }) {
            self.state.regional_source(city);
        } else {
            self.state.regional_power(city);
        }
        // A Dam or Aqueduct protects even distant worked plots before
        // growth on its completion turn (Windows 64, turn 187).
        if [old, current].iter().any(|d| {
            matches!(
                d.role,
                c6_rules::DistrictRole::Dam | c6_rules::DistrictRole::Aqueduct
            )
        }) {
            let affected: Vec<_> = self
                .state
                .climate
                .disasters
                .droughts
                .iter()
                .filter(|d| d.active)
                .flat_map(|d| d.plots)
                .filter(|&p| self.board().city_owner(p) == Some(city))
                .collect();
            if !affected.is_empty() {
                self.state.weather_yields(&affected);
            }
        }
        self.state.refresh_nearby_yields(plot);
        self.state.refresh_city_trade(city);
        if self.board().resource(plot).is_some()
            || self.board().feature(plot) == c6_rules::Feature::GeothermalFissure
            || self.board().improvement(plot).is_some()
        {
            self.extraction_changed(plot);
        }
        let canal = old.role == c6_rules::DistrictRole::Canal
            || current.role == c6_rules::DistrictRole::Canal;
        if canal {
            self.state.refresh_crossings(plot);
        }
        if canal || old.free_embark || current.free_embark {
            self.state.trade_tile_changed(plot);
        }
        self.land_use_changed(plot, true);
    }

    pub(super) fn replacement_structures(
        &mut self,
        city: CityId,
        districts: &[DistrictId],
        buildings: c6_core::BitMask128,
    ) {
        let Some(c) = self.state.cities.get(city) else {
            return;
        };
        let owner = c.owner;
        self.state.touch_city(city);
        self.state.war_sites_changed(city);
        for &id in districts {
            if let Some(d) = self.state.districts.get(id) {
                self.state
                    .city_effects_changed(&[city], CityChange::District(d.kind));
            }
        }
        for i in buildings.iter_ones() {
            self.state.city_effects_changed(
                &[city],
                CityChange::Building(self.state.rules().buildings[i].kind),
            );
        }
        self.city_membership_changed(owner, Some(city), buildings, &[]);
    }

    fn inherited_plots_changed(&mut self, id: CityId, wonders: &[WonderKind]) {
        if wonders.is_empty() {
            self.state.owned_yields(&[id]);
            self.state.refresh_city_trade(id);
        } else {
            self.state.touch_city(id);
            let owner = self.state.cities.get(id).unwrap().owner;
            self.city_membership_changed(owner, Some(id), c6_core::BitMask128::EMPTY, wonders);
        }
    }

    pub fn create_relic(
        &mut self,
        slot: crate::state::works::Slot,
        index: u8,
        creator: c6_core::UnitId,
        source: crate::state::works::RelicSource,
    ) {
        let origin = self.state.cities.get(slot.city).unwrap().owner;
        let turn = self.state.turn();
        self.state.relic_history.push(crate::state::works::Relic {
            index,
            origin,
            turn,
            source,
        });
        self.replace_work(
            slot,
            crate::state::works::Work {
                authorship: None,
                kind: c6_rules::WorkKind::Relic,
                relic: Some(index),
                artifact: None,
                creator,
                slot,
                movable_on: turn,
            },
        );
    }

    /// Adjust the stored build allowance. Great People keep their
    /// independent action counter in Unit::charges and bypass this path.
    pub fn change_build_charges(&mut self, unit: c6_core::UnitId, amount: i32) -> u8 {
        let previous = self.state.units.get(unit).unwrap().charges;
        if amount == 0 {
            return previous;
        }
        let remaining = i32::from(previous).saturating_add(amount).clamp(0, 255) as u8;
        self.set_unit_charges(unit, remaining);
        remaining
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
                self.state.board.sea_centers.insert(plot.index());
                self.map_changed(plot, true);
            }
        }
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
        self.set_improvement_by(plot, kind, self.state.board.owner(plot));
    }

    // Pillage, destruction and replacement all withdraw active modifiers.
    // A damaged site can still have a power source after annexation.
    fn retract_improvement_effects(&mut self, plot: PlotId) {
        let rules = self.state.rules();
        let b = &self.state.board;
        let (Some(kind), Some(city)) = (b.improvement(plot), b.city_owner(plot)) else {
            return;
        };
        if kind == ImprovementKind::Pyramid && !b.is_improvement_pillaged(plot) {
            // Amanitore's adjacent-pyramid bonus is a single requirement.
            // XP2 adds 51 Q8 ticks for +20% and subtracts 52 on removal.
            for id in self.state.centers_near(plot, 1) {
                let city = self.state.cities.get(id).unwrap();
                if self.state.players.get(city.owner).and_then(|p| p.leader)
                    != Some(c6_rules::Leader::Amanitore)
                {
                    continue;
                }
                let board = self.board();
                if board.geometry().neighborhood(city.plot, 1).any(|p| {
                    p != plot
                        && board.improvement(p) == Some(kind)
                        && !board.is_improvement_pillaged(p)
                }) {
                    continue;
                }
                let city = self.state.cities.get_mut(id).unwrap();
                city.construction_rounding.all_districts -= 1;
                self.state.touch_city(id);
            }
            return;
        }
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
                self.set_city_power_demand(city);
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
                Some(Growth) => self.adjust_city_growth_rounding(city, -1),
                Some(Military) => self.change_city_industry_rounding(city, true, -1),
                Some(Civilian) => self.change_city_industry_rounding(city, false, -1),
                _ => {}
            }
        }
    }

    pub fn remove_improvement(&mut self, plot: PlotId) {
        self.retract_improvement_effects(plot);
        self.set_improvement(plot, ImprovementKind::NONE);
    }

    pub fn build_improvement(
        &mut self,
        plot: PlotId,
        kind: ImprovementKind,
        builder: Option<PlayerId>,
    ) {
        if self.state.board.improvement(plot) != Some(kind) {
            self.retract_improvement_effects(plot);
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
            self.remove_city_renewable(city, RenewableSource::Improvement(plot));
        }
    }

    fn improvement_changed(&mut self, plot: PlotId, previous: ImprovementKind) {
        self.state.board.initialize_appeal(plot, 1);
        self.extraction_changed(plot);
        if let Some(owner) = self.board().owner(plot) {
            crate::diplomacy::agendas::luxuries_changed(self, &[owner]);
        }
        let kinds = [Some(previous), self.board().improvement(plot)];
        let mut renewable = false;
        let mut drought = false;
        let mut dome = false;
        let mut camp_or_pasture = false;
        let mut navigation = false;
        let mut amenities = false;
        for kind in kinds.into_iter().flatten().filter(|k| k.is_some()) {
            let def = self.state.rules().improvement(kind);
            if def.tunnel {
                self.state.trade_tile_changed(plot);
            }
            navigation |= kind == ImprovementKind::Polder
                || def.tunnel
                || def.movement_damage > 0
                || def.adjacent_movement_damage > 0;
            renewable |= def.renewable_power > 0;
            drought |= def.prevents_drought;
            amenities |= def.amenities != 0
                || def.water_amenity
                || def.amenity_limit_civic.is_some()
                || (matches!(
                    kind,
                    ImprovementKind::Camp | ImprovementKind::Pasture | ImprovementKind::Plantation
                ) && self
                    .state
                    .operating_wonder_city(c6_core::WonderKind::TempleArtemis)
                    .is_some());
            camp_or_pasture |= matches!(kind, ImprovementKind::Camp | ImprovementKind::Pasture);
            dome |= def.city_state == Some(c6_rules::CityState::Samarkand);
        }
        self.state.update_map_tile(plot);
        if navigation {
            self.state.update_navigation(plot);
        }
        self.invalidate_waypoints();
        self.report_plot(plot);
        if let Some(city) = self.board().city_owner(plot) {
            // Poundmaker counts destination camps and pastures for both
            // the sender's food and the recipient's gold on active routes.
            if camp_or_pasture {
                self.state.refresh_city_trade(city);
            }
            if drought {
                self.state.owned_yields(&[city]);
            } else if renewable || amenities || self.board().resource(plot).is_some() {
                self.state.refresh_nearby_yields(plot);
            } else {
                self.state.refresh_land_jobs(plot, city);
            }
            if renewable {
                self.state.regional_power(city);
            }
        } else {
            self.state.refresh_nearby_yields(plot);
        }
        if dome {
            for id in self
                .state
                .centers_near(plot, crate::economy::CITY_WORK_RADIUS as u16)
            {
                self.state.refresh_route_total(id);
            }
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
        b.retained_artemis.retain(|&p| p != plot);
        if kind.is_some() && kind != site.kind {
            // SetImprovementType calls RestoreVisualState for a new type.
            // It updates this layer for all living explorers, even outside
            // sight. Damage, repair and removal do not issue that report.
            let after = SightImprovement::read(b, plot);

            for (_, p) in self.state.players.iter_mut() {
                if p.alive && p.discovered.contains(i) && !p.visible.contains(i) {
                    after.remember(&mut p.remembered[i]);
                }
            }
        }
        let after = b.sight_owners(plot);
        self.plot_ownership_changed(plot, before, after);
        // SetImprovementType releases the old owner's sight before destruction.
        self.improvement_changed(plot, site.kind);
    }

    /// XP2's improvement builder rejects structural damage on impassable
    /// plots. A disaster can still count the attempt against its victim.
    pub fn damage_improvement(&mut self, plot: PlotId) {
        if !self.state.board.is_impassable(plot) && !self.state.board.is_improvement_pillaged(plot)
        {
            self.set_improvement_pillaged(plot, true);
        }
    }

    pub fn set_improvement_pillaged(&mut self, plot: PlotId, pillaged: bool) {
        let i = plot.index();
        let active = self.state.board.improvement(plot).filter(|_| !pillaged);
        self.state.board.record_mountain_transition(plot, active);
        if pillaged {
            if !self.state.board.is_improvement_pillaged(plot) {
                self.pillage_incident(plot);
                self.retract_improvement_effects(plot);
            }
            self.detach_renewable(plot);
            self.state.board.improvement_pillaged.insert(i);
            self.state.board.annexed_power.retain(|&p| p != plot);
        } else {
            self.state.board.improvement_pillaged.remove(i);
        }

        self.improvement_changed(plot, ImprovementKind::NONE);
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
        self.improvement_changed(plot, ImprovementKind::NONE);
    }

    pub fn pillage_building(&mut self, city_id: CityId, kind: BuildingKind) {
        let city = self.state.cities.get_mut(city_id).expect("live city");
        if city.has_operating_building(kind) {
            let center = city.plot;
            city.pending_renewables
                .retain(|&s| s != RenewableSource::Building(kind));
            // SetBuildingPercentComplete overwrites any pre-purchase balance.
            city.suspended
                .retain(|o| o.item != crate::state::ProductionItem::Building(kind));
            self.runtime.changes.supply.insert(city.owner.index());
            // SetPillaged updates the building's plot and its neighbors,
            // even across a city border (Windows 55, 1826249).
            self.set_city_building_pillaged(city_id, kind, true);
            self.pillage_incident(center);
        }
    }

    pub fn remove_city_building(&mut self, id: CityId, kind: BuildingKind) {
        use crate::state::{
            ProductionItem::{Building, RepairBuilding},
            ProductionOrder,
        };
        // RemoveBuilding clears the pillage flag, but the build queue
        // keeps the same production account (including repair credit).
        if let Some(city) = self.state.cities.get(id)
            && city.pillaged_buildings.contains(kind.index())
        {
            let item = Building(kind);
            let cost = crate::economy::city_production_cost_hundredths(self.state, city, item);
            let credit = cost
                - crate::economy::city_production_cost_hundredths(
                    self.state,
                    city,
                    RepairBuilding(kind),
                );
            let city = self.state.cities.get_mut(id).unwrap();
            if let Some(order) = city
                .queue
                .iter_mut()
                .chain(&mut city.suspended)
                .find(|o| o.item == RepairBuilding(kind))
            {
                order.item = item;
                order.progress += credit;
                order.cost = cost;
                self.queue_items_changed(id);
            } else if credit > 0 {
                self.suspend_city_order(
                    id,
                    ProductionOrder {
                        item,
                        cost,
                        progress: credit,
                        fraction: 0,
                    },
                );
            }
        }
        if let Some(city) = self
            .state
            .cities
            .get_mut(id)
            .filter(|c| c.has_building(kind))
        {
            if kind == BuildingKind::Monument {
                city.trajan_monument = false;
            }
            if kind == BuildingKind::BasilikoiPaides {
                city.lost_basilikoi_grants += 1;
            }
            city.venues
                .retain(|&v| v != crate::state::works::Venue::Building(kind));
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
            if kind == BuildingKind::Palace {
                city.revival_palace = false;
            }
            city.pending_renewables
                .retain(|&s| s != RenewableSource::Building(kind));
            city.building_plots.retain(|&(k, _)| k != kind);
            city.building_eras.retain(|&(id, _)| id != kind);
            clear_repair(city, kind);
            self.runtime.changes.supply.insert(city.owner.index());
            self.building_changed(id, kind);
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
        let old = std::mem::replace(&mut player.facts.capital, to);
        player.original_capital = to;
        player.home_continent = Some(self.state.board.continent(city.plot));
        self.state.capital_pressure(owner, old, to);
        self.state.envoy_thresholds(owner);
        // Capital and home-continent tests use the current seat during income calculation.
        self.empire_income(owner);
        self.state.player_trade(owner);
        self.set_city_is_original_capital(original, false);
        self.set_city_is_original_capital(to, true);
    }

    pub fn add_city_building(&mut self, city_id: CityId, kind: BuildingKind) {
        let city = self.state.cities.get_mut(city_id).expect("live city");
        if !city.has_operating_building(kind) {
            let era = self.state.world_era;
            city.building_eras.retain(|&(id, _)| id != kind);
            if era != c6_rules::Era::Ancient {
                city.building_eras.push((kind, era));
            }
        }
        let repaired = city.pillaged_buildings.contains(kind.index());
        let plot = city.building_plot(kind);
        city.buildings.insert(kind.index());
        clear_repair(city, kind);
        self.runtime.changes.supply.insert(city.owner.index());
        self.building_changed(city_id, kind);
        if repaired && let Some(plot) = plot {
            self.update_appeal(plot, 1);
        }
    }

    pub fn insert_district(&mut self, mut district: District) -> DistrictId {
        let id = DistrictId::from_index(self.state.districts.slot_count());
        district.id = id;
        let city_id = district.city;
        let constructed = district.completed;
        if constructed {
            self.recheck_adjacency(district.kind);
        }
        let plot = district.plot;

        if constructed && !district.pillaged {
            self.grant_scottish_enlightenment(city_id, district.kind);
        }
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
        self.state.war_sites_changed(city_id);
        preserve(self, Edit::District(plot));
        self.district_site_changed(city_id, plot, district.kind);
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
            self.remove_district_grants(id);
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

    // PlotAdjacentDistrictTypeMatches listens globally for construction
    // and destruction of the requested type, but not for pillage or repair.
    pub(super) fn recheck_adjacency(&mut self, kind: DistrictKind) {
        let mut plots = Vec::new();
        self.state.board.retained_adjacency.retain(|&(p, k, _)| {
            if k == kind {
                plots.push(p);
            }
            k != kind
        });
        if !plots.is_empty() {
            self.state.refresh_territory(plots, &[]);
        }
    }

    pub(super) fn retain_adjacency(&mut self, plot: PlotId, kind: DistrictKind, active: bool) {
        use DistrictKind::*;
        let kind = self.rules().district(kind).replaces.unwrap_or(kind);
        let leader = match kind {
            TheaterSquare => c6_rules::Leader::Magnificence,
            Aqueduct | HolySite => c6_rules::Leader::Jayavarman,
            _ => return,
        };
        let b = &self.state.board;
        let mut retained = Vec::new();
        for p in b
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if b.owner(p)
                .and_then(|o| self.state.players.get(o))
                .and_then(|p| p.leader)
                != Some(leader)
                || b.retained_adjacency
                    .iter()
                    .any(|&(q, k, _)| q == p && k == kind)
            {
                continue;
            }
            let matched = active
                || b.geometry()
                    .neighbors_raw(p)
                    .into_iter()
                    .filter(|&n| n != plot)
                    .filter_map(|n| self.state.districts.get(b.district(n.into_option()?)?))
                    .any(|d| {
                        d.completed
                            && !d.pillaged
                            && (d.kind == kind
                                || self.rules().district(d.kind).replaces == Some(kind))
                    });
            retained.push((p, kind, matched));
        }
        self.state.board.retained_adjacency.extend(retained);
    }

    fn remove_district_inner(&mut self, id: DistrictId, release_slot: bool) {
        if let Some(&d) = self.state.districts.get(id) {
            // The destroyed signal fires before the district leaves its plot.
            self.recheck_adjacency(d.kind);
            self.retain_adjacency(d.plot, d.kind, d.completed && !d.pillaged);
        }
        let Some(d) = self.state.districts.remove(id) else {
            return;
        };
        self.state
            .board
            .inland_districts
            .retain(|&(_, p)| p != d.plot);
        self.state.forget_district_income(d.city, id);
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
        }
        self.state.war_sites_changed(d.city);
        // OnDistrictDestroyed runs before Districts::Destroy erases the
        // entry. Existing requirements still count the lost district
        // until the next district signal (Windows 52, Theater Square).
        if release_slot
            && d.completed
            && !d.pillaged
            && self.rules().district(d.kind).specialty
            && let Some(c) = self.state.cities.get(d.city)
        {
            let threshold = 1 + c
                .districts
                .iter()
                .filter_map(|&id| self.state.districts.get(id))
                .filter(|d| d.completed && !d.pillaged && self.rules().district(d.kind).specialty)
                .count() as u8;
            self.retain_city_specialty_requirements(c.owner, d.city, threshold);
        }
        preserve(self, Edit::District(d.plot));
        self.district_site_changed(d.city, d.plot, d.kind);
    }

    /// Re-run placement before restoring the old city's purchased plots.
    /// The influence contest must see vacant land without the old districts
    /// or improvements. Restoration itself never earns an annexation.
    pub(crate) fn detach_inherited_plots(&mut self, id: CityId) -> Vec<InheritedPlot> {
        let city = self.state.cities.get_mut(id).expect("transferred city");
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
            sites.push(InheritedPlot {
                plot: p,
                district: b.district[i],
                wonder: b.wonder[i],
                improvement: b.improvement[i],
                builder: b.improvement_owner[i],
                pillaged: b.is_improvement_pillaged(p),
            });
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
            b.improvement[i] = ImprovementKind::NONE;
            b.improvement_owner[i] = PlayerId::NONE;
            b.improvement_pillaged.remove(i);
        }
        for site in &sites {
            if site.district.is_some() {
                preserve(self, Edit::District(site.plot));
            }
            self.state.border_changed(site.plot, Some(id));
            self.state.refresh_nearby_yields(site.plot);
            self.extraction_changed(site.plot);
            self.state.refresh_crossings(site.plot);
            self.map_changed(site.plot, true);
        }
        let wonders: Vec<_> = sites
            .iter()
            .filter(|p| p.wonder.is_some())
            .map(|p| p.wonder)
            .collect();
        self.inherited_plots_changed(id, &wonders);
        sites
    }

    pub(crate) fn restore_inherited_plots(&mut self, id: CityId, sites: Vec<InheritedPlot>) {
        let owner = self.state.cities.get(id).unwrap().owner;
        let mut wonders = Vec::new();
        for InheritedPlot {
            plot: p,
            district,
            wonder,
            improvement,
            builder,
            pillaged,
        } in sites
        {
            let city = self.state.cities.get_mut(id).unwrap();
            let b = &mut self.state.board;
            let i = p.index();
            let before = b.sight_owners(p);
            let former = b.city_owner(p);
            if former != Some(id) {
                city.territory.push(p);
                b.owner[i] = owner;
                b.city_owner[i] = id;
                b.submerged_land_domain.remove(i);
                b.retained_tundra.retain(|&plot| plot != p);
                b.inland_auckland.retain(|&(_, plot)| plot != p);
                b.pre_flood_effects.retain(|&(plot, _)| plot != p);
            }
            b.district[i] = district;
            b.wonder[i] = wonder;
            if let Some(kind) = b.wonder(p) {
                wonders.push(kind);
                self.state.wonders_built[kind.index()] = WonderStatus::Standing(id);
            }
            b.improvement[i] = improvement;
            b.improvement_owner[i] = builder;
            if pillaged {
                b.improvement_pillaged.insert(i);
            }

            let after = b.sight_owners(p);
            if district.is_some() {
                preserve(self, Edit::District(p));
            }
            self.state.border_changed(p, former);
            self.plot_ownership_changed(p, before, after);
            self.extraction_changed(p);
            self.state.refresh_crossings(p);
            self.map_changed(p, true);
        }
        self.inherited_plots_changed(id, &wonders);
        self.runtime.changes.supply.insert(owner.index());
    }

    pub(crate) fn lose_acquired_plot(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.plots_acquired -= 1;
        }
    }

    /// Move the territorial indexes together. The caller resolves any
    /// unfinished construction and improvement eligibility.
    pub fn transfer_territory(&mut self, new_city: CityId, plot: PlotId) {
        if self.state.cities.get(new_city).is_none() {
            return;
        }
        let previous = self.state.board.city_owner(plot);
        if let Some(old) = previous {
            if old == new_city {
                return;
            }
            if let Some(c) = self.state.cities.get_mut(old) {
                c.pending_renewables
                    .retain(|&s| s != RenewableSource::Improvement(plot));
                c.territory.retain(|&p| p != plot);
                let worked = c.worked_plots.contains(&plot);
                c.worked_plots.retain(|&p| p != plot);
                c.locked_plots.retain(|&p| p != plot);
                self.runtime.changes.supply.insert(c.owner.index());
                if worked {
                    self.state.refresh_workers(old);
                }
            }
        }
        // XP2 attributes a park to the owner of its southern base tile.
        let mut moved_park = false;
        for park in &mut self.state.parks {
            if park.plots[3] == plot {
                moved_park = true;
                park.city = new_city;
            }
        }
        self.claim_plot_for_city(new_city, plot);
        if let Some(old) = previous {
            if moved_park
                || self
                    .board()
                    .improvement(plot)
                    .is_some_and(|k| self.state.rules().improvement(k).prevents_drought)
            {
                self.state.owned_yields(&[old]);
            } else {
                self.state.local_income(old);
            }
            self.state.refresh_city_trade(old);
            self.state.regional_power(old);
        }
    }

    pub fn place_wonder_site(&mut self, site: crate::state::WonderSite) {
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
        self.state.war_sites_changed(site.city);
        self.state.board.wonder_sites.push(site);
        self.state.refresh_nearby_yields(site.plot);
        self.land_use_changed(site.plot, true);
    }

    pub fn take_wonder_site(&mut self, plot: PlotId) -> Option<crate::state::WonderSite> {
        let site = self.clear_wonder_marker(plot)?;
        self.state
            .board
            .inland_districts
            .retain(|&(_, p)| p != plot);
        if let Some(c) = self.state.cities.get_mut(site.city) {
            c.wonder_districts.retain(|&(_, p)| p != plot);
            let owner = self.state.players.get_mut(c.owner).unwrap();
            owner.detach_wonder(plot);
            owner.refresh_specialties(site.city);
        }
        self.state.war_sites_changed(site.city);
        self.state.local_income(site.city);
        Some(site)
    }

    fn clear_wonder_marker(&mut self, plot: PlotId) -> Option<crate::state::WonderSite> {
        let sites = &mut self.state.board.wonder_sites;
        let i = sites.iter().position(|s| s.plot == plot)?;
        let site = sites.swap_remove(i);
        self.state.refresh_nearby_yields(plot);
        self.land_use_changed(plot, true);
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
                        self.set_district_suspended(id, 0, 0);
                    }
                }
            }
        }
    }

    // The wonder affects improvements across city and player borders.
    pub(super) fn artemis_amenities(&mut self, plot: PlotId, razed: bool) {
        let plots: Vec<_> = self
            .board()
            .geometry()
            .neighborhood(plot, 4)
            .filter(|&p| {
                self.board().city_owner(p).is_some()
                    && matches!(
                        self.board().improvement(p),
                        Some(
                            ImprovementKind::Camp
                                | ImprovementKind::Pasture
                                | ImprovementKind::Plantation
                        )
                    )
            })
            .collect();
        if razed {
            // Razing the host does not fire OnBuildingDestroyed for the
            // surviving improvements. Their existing grants outlive the city.
            self.state.board.retained_artemis = plots;
        } else {
            self.state.refresh_territory(plots, &[]);
        }
    }

    fn wonder_changed(&mut self, id: CityId, kind: WonderKind, plot: PlotId) {
        if matches!(
            kind,
            WonderKind::HalicarnassusMausoleum | WonderKind::StBasilsCathedral | WonderKind::Petra
        ) {
            self.state
                .board
                .pre_flood_effects
                .retain(|&(_, source)| source != c6_rules::ModifierSource::Wonder(kind));
        }
        self.state.board.initialize_appeal(plot, 1);
        use c6_rules::{Channel, TargetKind};
        if let Some(c) = self.state.cities.get(id) {
            let owner = c.owner;
            self.runtime.changes.supply.insert(owner.index());
            self.state.envoy_thresholds(owner);
            self.empire_effects_changed(owner, CityChange::Wonder(kind));
            let def = self.state.rules().wonder(kind);
            // Great Bath credits earlier floods across the host city. Damage
            // or removal withdraws that same credit, even on distant plots.
            if def.prevents_floods {
                self.refresh_floodplain_faith(id);
            }
            if kind == WonderKind::TempleArtemis {
                self.artemis_amenities(plot, false);
            }
            let effects = &def.modifiers;
            // Some wonders (Eiffel Tower, Huey Teocalli) affect every city.
            if effects.iter().any(|m| {
                m.target == TargetKind::Plot
                    || matches!(m.channel, Channel::Appeal | Channel::FeatureAppeal)
            }) {
                let cities = self.state.players.get(owner).unwrap().cities.clone();
                // ChangeExtraAppeal changes the city immediately. Plots keep
                // their last recorded value until their next appeal update.
                if effects.iter().any(|m| m.channel == Channel::Appeal) {
                    for &site in &cities {
                        self.state.preserve_city_appeal(site);
                    }
                }
                self.state.owned_yields(&cities);
            } else {
                self.state.refresh_nearby_yields(plot);
                if effects
                    .iter()
                    .any(|m| m.channel == Channel::DistrictAdjacencyFlat)
                {
                    for city in self.state.players.get(owner).unwrap().cities.clone() {
                        self.state.district_adjacencies(city);
                    }
                }
                if effects.iter().any(|m| m.target == TargetKind::City) {
                    self.empire_income(owner);
                }
            }
            self.state.player_trade(owner);
        }
        self.state.refresh_crossings(plot);
        let wonder = self.rules().wonder(kind);
        if wonder.bridge || wonder.canal {
            self.state.trade_tile_changed(plot);
        }
        self.land_use_changed(plot, true);
    }

    /// The building and its works survive. Only the building is damaged,
    /// never the internal district used by adjacency and appeal.
    pub fn set_wonder_pillaged(&mut self, plot: PlotId, damaged: bool) {
        let Some(kind) = self.state.board.wonder(plot) else {
            return;
        };
        let Some(id) = self.state.wonder_city(kind) else {
            return;
        };
        let Some(c) = self.state.cities.get(id) else {
            return;
        };
        let was_damaged = self.state.board.wonder_pillaged(kind);
        self.state.board.clear_wonder_damage(kind);
        if damaged {
            self.state
                .board
                .damaged_wonders
                .push(crate::state::board::WonderDamage {
                    kind,
                    credited: false,
                    construction_plot: None,
                });
            if !was_damaged {
                self.pillage_incident(c.plot);
            }
        }
        self.wonder_changed(id, kind, plot);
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
        self.state
            .board
            .inland_districts
            .retain(|&(_, p)| p != plot);
        self.state.board.wonder[plot.index()] = WonderKind::NONE;
        let venue = crate::state::works::Venue::Wonder(kind);
        city.venues.retain(|&v| v != venue);
        city.wonder_districts.retain(|&(_, p)| p != plot);
        let owner = self.state.players.get_mut(city.owner).unwrap();
        owner.detach_wonder(plot);
        owner.refresh_specialties(id);
        self.state.war_sites_changed(id);
        self.wonder_changed(id, kind, plot);
        self.extraction_changed(plot);
        self.remove_works_in_venue(id, venue);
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
        self.state.war_sites_changed(city_id);
        self.wonder_changed(city_id, kind, plot);
        self.extraction_changed(plot);
    }
}
