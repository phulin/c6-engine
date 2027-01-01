use super::*;
use crate::state::entities::ConstructionRounding;
use c6_core::{BuildingKind, DistrictId, DistrictKind};
use c6_rules::Channel;
impl WorldMut<'_> {
    pub(crate) fn reset_unfinished_district(&mut self, id: DistrictId) {
        let d = self.state.districts.get_mut(id).unwrap();
        let before = crate::state::reports::SightDistrict::from(&*d);
        d.pillaged = false;
        d.construction_cost = 0;
        d.suspended_progress = 0;
        d.suspended_fraction = 0;
        self.district_activity(before);
    }
    pub(crate) fn transfer_district_defenses(&mut self, id: DistrictId, kind: DistrictKind) {
        let rules = self.state.rules();
        let d = self.state.districts.get_mut(id).unwrap();
        // Manager::Transfer creates the recipient's district before
        // SetDamage clamps the old damage to its new capacity. An
        // Industrial Zone can gain or lose its entire garrison here.
        let damage = d.max_hp - d.hp;
        let before = crate::state::reports::SightDistrict::from(&*d);
        d.kind = kind;
        d.max_hp = crate::economy::defenses::district_garrison(rules.district(kind));
        d.hp = (d.max_hp - damage).clamp(0, d.max_hp);
        if d.max_hp == 0 {
            d.outer_hp = 0;
            d.outer_max_hp = 0;
        }
        // Transfer copies cost, damage and pillage state. Tesla
        // and Paxton adjusted the original district instance.
        // Each surviving building attaches once to the new district,
        // even when the transfer immediately replays its pillage.
        d.repair_air_slots = 0;
        d.extra_regional_range = 0;
        d.extra_regional_production = 0;
        d.extra_regional_entertainment = 0;
        d.suspended_progress = 0;
        d.suspended_fraction = 0;
        d.strikes_remaining = 0;
        self.grant_scottish_enlightenment(before.city, kind);
        self.district_activity(before);
    }
    pub(crate) fn place_palace(&mut self, id: CityId, palace: BuildingKind) {
        let c = self.state.cities.get_mut(id).unwrap();
        c.building_plots.push((palace, c.plot));
        c.venues.push(crate::state::works::Venue::Building(palace));
        self.building_changed(id, palace);
    }
    pub(crate) fn restore_building_site(
        &mut self,
        id: CityId,
        replacement: BuildingKind,
        plot: Option<PlotId>,
        era: Option<c6_rules::Era>,
    ) {
        let rules = self.state.rules();
        let c = self.state.cities.get_mut(id).unwrap();
        if let Some(plot) = plot {
            c.building_plots.push((replacement, plot));
        }
        // SetEraCreated uses the old building's era, even when
        // the replacement is newer. Ancient is stored implicitly.
        c.building_eras.retain(|&(k, _)| k != replacement);
        if let Some(era) = era {
            c.building_eras.push((replacement, era));
        }
        if rules.building(replacement).work_slots > 0 {
            c.venues
                .push(crate::state::works::Venue::Building(replacement));
        };
        self.building_changed(id, replacement);
    }
    pub(crate) fn adjust_wonder_rounding(&mut self, id: CityId, start: Era, end: Era, ticks: i32) {
        let c = self.state.cities.get_mut(id).unwrap();
        for slot in &mut c.construction_rounding.wonders[start as usize..=end as usize] {
            *slot += ticks;
        }
        self.state.touch_city(id);
    }
    pub(crate) fn adjust_military_rounding(&mut self, id: CityId, ticks: i32) {
        let c = self.state.cities.get_mut(id).unwrap();
        c.construction_rounding.military += ticks;
        self.state.touch_city(id);
    }
    pub(crate) fn adjust_construction_rounding(
        &mut self,
        id: CityId,
        channel: Channel,
        kind: DistrictKind,
        ticks: i32,
    ) {
        let c = self.state.cities.get_mut(id).unwrap();
        let data = &mut c.construction_rounding;
        let rows = if channel == Channel::DistrictProductionPercent {
            &mut data.districts
        } else {
            &mut data.buildings
        };
        ConstructionRounding::record(rows, kind, ticks);
        self.state.touch_city(id);
    }
    pub(crate) fn adjust_production_rounding(&mut self, id: CityId, channel: Channel, ticks: i32) {
        let c = self.state.cities.get_mut(id).unwrap();
        match channel {
            Channel::WonderProductionPercent => c.construction_rounding.all_wonders += ticks,
            Channel::SpaceProductionPercent => c.project_rounding.space += ticks,
            Channel::GrowthPercent => c.growth_rounding_q8 += ticks,
            _ => c.project_rounding.all += ticks,
        };
        self.state.touch_city(id);
    }
    pub(crate) fn grant_extra_district(&mut self, id: CityId) {
        let c = self.state.cities.get_mut(id).unwrap();
        c.engineers.districts += 1;
        self.state.touch_city(id);
    }
    pub(crate) fn grant_engineer_housing(&mut self, id: CityId, h: i16, a: i16) {
        let c = self.state.cities.get_mut(id).unwrap();
        c.engineers.housing += h;
        c.engineers.amenities += a;
        self.state.change_amenities(id, i32::from(a));
        self.state.touch_city(id);
    }
    pub(crate) fn grant_bank_slots(&mut self, id: CityId, bank: BuildingKind) {
        let c = self.state.cities.get_mut(id).unwrap();
        // ChangeExtraGreatWorkSlots stores the bonus even if
        // the separate free building grant failed.
        c.medici_bank = Some(bank);
        if c.has_building(bank) {
            let venue = crate::state::works::Venue::Building(bank);
            c.venues.retain(|&v| v != venue);
            c.venues.push(venue);
        };
        self.state.works_changed(id);
    }
    pub(crate) fn increase_orbital_speed(&mut self, id: CityId) {
        let c = self.state.cities.get_mut(id).unwrap();
        c.orbital_speed = c.orbital_speed.saturating_add(1);
        self.state.touch_city(id);
    }
    pub(crate) fn build_terrestrial_laser(&mut self, id: CityId) {
        let rules = self.state.rules();
        let c = self.state.cities.get_mut(id).unwrap();
        c.terrestrial_lasers = c.terrestrial_lasers.saturating_add(1);
        c.refresh_power_demand(rules);
        self.state.power_changed(id);
    }
    pub(crate) fn accumulate_city_pressure(&mut self, id: CityId, actor: PlayerId, pressure: i64) {
        let c = self.state.cities.get_mut(id).unwrap();
        crate::diplomacy::loyalty::accumulate(c, actor, pressure);
        self.state.touch_city(id);
    }
}
