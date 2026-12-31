use super::*;
use crate::state::ProductionOrder;
use crate::state::entities::{CityIdentity, FreeCity, LoyaltyTrend, Retaliation};
use c6_core::{BitMask128, BitMask192, BuildingKind, DistrictKind, ReligionId};

impl WorldMut<'_> {
    pub(crate) fn founding_name(&mut self, owner: PlayerId, name: String) -> String {
        use c6_rules::city_names::{NAMES, POOLS};

        let used = &self.state.used_city_names;
        if !name.is_empty() {
            if let Some(id) = NAMES.iter().position(|&key| key == name)
                && !used.contains(&(id as u16))
            {
                self.state.used_city_names.push(id as u16);
            }
            return name;
        }

        let p = self.state.players.get(owner).unwrap();
        let civ = self.rules().leader(p.leader).map(|l| l.civilization);
        let available = |id: &u16| !used.contains(id);
        let pool = POOLS.iter().find(|pool| {
            civ.is_some() && pool.major == civ
                || p.city_state.is_some() && pool.minor == p.city_state
        });
        let capital = pool
            .filter(|_| p.cities.is_empty())
            .and_then(|pool| pool.capital(p.leader))
            .filter(available);
        let selected = capital
            .or_else(|| {
                let pool = pool?;
                let depth = if pool.minor.is_some() { 1 } else { 10 };
                let names: Vec<_> = pool.names().filter(available).take(depth).collect();
                let n = names.len();
                if n == 0 {
                    return None;
                }
                let mut roll = self.state.rng.gameplay.draw_index(n * (n + 1) / 2);
                for (id, weight) in names.into_iter().zip((1..=n).rev()) {
                    if roll < weight {
                        return Some(id);
                    }
                    roll -= weight;
                }
                unreachable!()
            })
            .or_else(|| {
                // Include eliminated majors when excluding civilizations from the fallback.
                POOLS
                    .iter()
                    .filter(|pool| {
                        pool.major.is_none_or(|civ| {
                            !self.state.players.iter().any(|(_, p)| {
                                self.rules()
                                    .leader(p.leader)
                                    .is_some_and(|l| l.civilization == civ)
                            })
                        })
                    })
                    .flat_map(|pool| pool.names())
                    .find(available)
            })
            .or_else(|| (0..NAMES.len() as u16).find(available));

        let Some(id) = selected else {
            return "LOC_CITY_NAME_BLANK".into();
        };
        self.state.used_city_names.push(id);
        NAMES[id as usize].to_owned()
    }

    pub fn set_city_population(&mut self, id: CityId, population: u16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            let majority = city.majority_religion();
            city.set_population(population);
            self.population_changed(id, majority);
        }
    }

    pub fn set_city_hp(&mut self, id: CityId, hp: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.hp = hp;
        }
        self.state.touch_city(id);
    }

    pub fn damage_city_hp(&mut self, id: CityId, damage: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.hp = city.hp.saturating_sub(damage);
        }
        self.state.touch_city(id);
    }

    pub fn heal_city(&mut self, id: CityId, amount: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.hp = city.hp.saturating_add(amount).min(city.max_hp);
        }
        self.state.touch_city(id);
    }

    pub fn set_city_walls(&mut self, id: CityId, hp: i16, max_hp: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.outer_hp = hp;
            city.outer_max_hp = max_hp;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_outer_hp(&mut self, id: CityId, hp: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.outer_hp = hp;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_strikes(&mut self, id: CityId, count: u8) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.strikes_remaining = count;
        }
        self.state.touch_city(id);
    }

    pub fn consume_city_strike(&mut self, id: CityId) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.strikes_remaining = city.strikes_remaining.saturating_sub(1);
        }
        self.state.touch_city(id);
    }

    pub fn set_city_occupied(&mut self, id: CityId, occupied: bool) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.occupied = occupied;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_occupation(
        &mut self,
        id: CityId,
        previous: Option<PlayerId>,
        grievances: Vec<(PlayerId, i32)>,
        occupied: bool,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.owner_before_occupation = previous;
            city.occupation_grievances = grievances;
            city.occupied = occupied;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_owner_before_occupation(&mut self, id: CityId, previous: Option<PlayerId>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.owner_before_occupation = previous;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_occupation_grievances(&mut self, id: CityId, grievances: Vec<(PlayerId, i32)>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.occupation_grievances = grievances;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_original_owner(&mut self, id: CityId, owner: PlayerId) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.original_owner = owner;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_identity(&mut self, id: CityId, identity: CityIdentity) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.identity = identity;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_worked_plots(&mut self, id: CityId, plots: Vec<PlotId>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.worked_plots = plots;
        }
        self.state.refresh_workers(id);
    }

    pub fn set_city_locked_plots(&mut self, id: CityId, plots: Vec<PlotId>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.locked_plots = plots;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_workers(&mut self, id: CityId, worked: Vec<PlotId>, locked: Vec<PlotId>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.worked_plots = worked;
            city.locked_plots = locked;
        }
        self.state.refresh_workers(id);
    }

    pub fn add_city_religion_pressure(&mut self, id: CityId, religion: ReligionId, amount: i32) {
        self.add_city_pressure_q8(id, religion, amount.saturating_mul(256));
    }

    pub fn add_city_pressure_q8(&mut self, id: CityId, religion: ReligionId, amount: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            let before = city.majority_religion();
            city.add_pressure_q8(religion, amount);
            self.pressure_changed(id, before);
        }
    }

    pub fn remove_city_religion_pressure(
        &mut self,
        id: CityId,
        religion: ReligionId,
        percent: i32,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            let before = city.majority_religion();
            city.remove_other_religions(religion, percent);
            self.pressure_changed(id, before);
        }
    }

    pub fn found_city_religion(&mut self, id: CityId, religion: ReligionId) {
        if let Some(city) = self.state.cities.get_mut(id) {
            let before = city.majority_religion();
            city.found_religion(religion);
            self.pressure_changed(id, before);
        }
    }

    pub fn set_city_faiths(&mut self, id: CityId, faiths: Vec<crate::state::CityFaith>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            let before = city.majority_religion();
            city.faiths = faiths;
            self.pressure_changed(id, before);
        }
    }

    fn loyalty_changed(&mut self, id: CityId, was_full: bool, recheck: bool) {
        if recheck {
            let target = crate::diplomacy::loyalty::transfer_target(
                self.state,
                self.state.cities.get(id).unwrap(),
            );
            self.state.cities.get_mut(id).unwrap().identity.transfer = target;
        }
        // Only the Monument's extra culture enters fixed income.
        if was_full != (self.state.cities.get(id).unwrap().loyalty == 100) {
            self.state.local_income(id);
        } else {
            self.state.touch_city(id);
        }
    }

    pub fn set_city_loyalty(&mut self, id: CityId, loyalty: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            let full = city.loyalty == 100;
            city.loyalty = loyalty;
            self.loyalty_changed(id, full, true);
        }
    }

    pub fn set_city_loyalty_q8(&mut self, id: CityId, loyalty: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            let full = city.loyalty == 100;
            city.set_loyalty_q8(loyalty);
            self.loyalty_changed(id, full, true);
        }
    }

    pub fn change_city_loyalty(&mut self, id: CityId, delta_q8: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            let full = city.loyalty == 100;
            city.change_loyalty_q8(delta_q8);
            self.loyalty_changed(id, full, delta_q8 != 0);
        }
    }

    pub fn set_city_food(&mut self, id: CityId, stored: i32, fraction: u8) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.food_stored = stored;
            city.food_fraction = fraction;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_culture(&mut self, id: CityId, stored: i32, fraction: u8) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.culture_stored = stored;
            city.culture_fraction = fraction;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_production_overflow(&mut self, id: CityId, stored: i32, fraction: u8) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.production_overflow = stored;
            city.overflow_fraction = fraction;
        }
        self.state.touch_city(id);
    }

    pub fn clear_city_queue(&mut self, id: CityId) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.queue.clear();
            city.construction_requests.clear();
        }
        self.state.queue_changed(id);
    }

    pub fn remove_city_order(&mut self, id: CityId, index: usize) -> Option<ProductionOrder> {
        let removed = self
            .state
            .cities
            .get_mut(id)
            .and_then(|city| (index < city.queue.len()).then(|| city.queue.remove(index)));
        if removed.is_some() {
            self.prune_construction_requests(id);
            self.state.queue_changed(id);
        }
        removed
    }

    pub fn insert_city_order(&mut self, id: CityId, index: usize, order: ProductionOrder) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.queue.insert(index.min(city.queue.len()), order);
        }
        self.state.queue_changed(id);
    }

    pub fn set_city_order(&mut self, id: CityId, index: usize, order: ProductionOrder) {
        if let Some(city) = self.state.cities.get_mut(id)
            && let Some(slot) = city.queue.get_mut(index)
        {
            *slot = order;
        }
        self.prune_construction_requests(id);
        self.state.queue_changed(id);
    }

    pub fn set_city_order_progress(
        &mut self,
        id: CityId,
        index: usize,
        progress: i32,
        fraction: u8,
    ) {
        if let Some(city) = self.state.cities.get_mut(id)
            && let Some(order) = city.queue.get_mut(index)
        {
            order.progress = progress;
            order.fraction = fraction;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_order_cost(&mut self, id: CityId, index: usize, cost: i32) {
        if let Some(city) = self.state.cities.get_mut(id)
            && let Some(order) = city.queue.get_mut(index)
        {
            order.cost = cost;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_queue(&mut self, id: CityId, queue: Vec<ProductionOrder>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.queue = queue;
            city.construction_requests
                .retain(|req| city.queue.iter().any(|o| req.matches(o.item)));
        }
        self.state.queue_changed(id);
    }

    pub fn set_city_building_plot(
        &mut self,
        id: CityId,
        kind: c6_core::BuildingKind,
        plot: Option<PlotId>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.building_plots.retain(|&(k, _)| k != kind);
            if let Some(plot) = plot {
                city.building_plots.push((kind, plot));
            }
        }
        self.building_changed(id, kind);
    }

    pub fn set_city_trading_post(&mut self, id: CityId, player: PlayerId, has_post: bool) {
        if let Some(city) = self.state.cities.get_mut(id) {
            if has_post {
                city.trading_posts.insert(player.index());
            } else {
                city.trading_posts.remove(player.index());
            }
        }
        self.state.refresh_posts(id);
    }

    pub fn add_city_siphoned_gold(&mut self, id: CityId, amount: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.siphoned_gold = city.siphoned_gold.saturating_add(amount);
        }
        self.state.touch_city(id);
    }

    pub fn adjust_city_engineer_appeal(&mut self, id: CityId, amount: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.engineers.appeal = city.engineers.appeal.saturating_add(amount);
        }
        self.state.owned_yields(&[id]);
    }

    pub fn set_district_pillaged(&mut self, id: DistrictId, pillaged: bool) {
        let Some(d) = self.state.districts.get_mut(id) else {
            return;
        };
        if d.pillaged == pillaged {
            return;
        }
        let before = crate::state::reports::SightDistrict::from(&*d);
        d.pillaged = pillaged;
        self.district_activity(before);
    }

    pub fn set_district_hp(&mut self, id: DistrictId, hp: i16) {
        if let Some(district) = self.state.districts.get_mut(id) {
            district.hp = hp;
            let host = district.city;
            self.state.touch_city(host);
        }
    }

    pub fn damage_district_hp(&mut self, id: DistrictId, damage: i16) {
        if let Some(district) = self.state.districts.get_mut(id) {
            district.hp = district.hp.saturating_sub(damage);
            let host = district.city;
            self.state.touch_city(host);
        }
    }

    pub fn heal_district(&mut self, id: DistrictId, amount: i16) {
        if let Some(district) = self.state.districts.get_mut(id) {
            district.hp = district.hp.saturating_add(amount).min(district.max_hp);
            let host = district.city;
            self.state.touch_city(host);
        }
    }

    pub fn set_district_outer_walls(&mut self, id: DistrictId, hp: i16, max_hp: i16) {
        if let Some(district) = self.state.districts.get_mut(id) {
            district.outer_hp = hp;
            district.outer_max_hp = max_hp;
            let host = district.city;
            self.state.touch_city(host);
        }
    }

    pub fn set_district_strikes(&mut self, id: DistrictId, count: u8) {
        if let Some(district) = self.state.districts.get_mut(id) {
            district.strikes_remaining = count;
            let host = district.city;
            self.state.touch_city(host);
        }
    }

    pub fn consume_district_strike(&mut self, id: DistrictId) {
        if let Some(district) = self.state.districts.get_mut(id) {
            district.strikes_remaining = district.strikes_remaining.saturating_sub(1);
            let host = district.city;
            self.state.touch_city(host);
        }
    }

    pub fn set_district_last_damage_turn(&mut self, id: DistrictId, turn: Option<u32>) {
        if let Some(district) = self.state.districts.get_mut(id) {
            district.last_damage_turn = turn;
            let host = district.city;
            self.state.touch_city(host);
        }
    }

    pub fn set_district_suspended(&mut self, id: DistrictId, progress: i32, fraction: u8) {
        if let Some(district) = self.state.districts.get_mut(id) {
            district.suspended_progress = progress;
            district.suspended_fraction = fraction;
            let host = district.city;
            self.state.touch_city(host);
        }
    }

    pub fn set_district_cost(&mut self, id: DistrictId, cost: i32) {
        if let Some(district) = self.state.districts.get_mut(id) {
            district.construction_cost = cost;
            let host = district.city;
            self.state.touch_city(host);
        }
    }

    pub fn complete_district(&mut self, id: DistrictId) {
        if let Some(district) = self.state.districts.get_mut(id) {
            let before = crate::state::reports::SightDistrict::from(&*district);
            district.completed = true;
            district.suspended_progress = 0;
            district.suspended_fraction = 0;
            self.district_activity(before);
        }
    }

    pub fn set_city_barrier_repair_credit(
        &mut self,
        id: CityId,
        value: Option<(BuildingKind, i32)>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.barrier_repair_credit = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_citizen_focus(
        &mut self,
        id: CityId,
        directive: crate::state::FocusDirective,
        enabled: bool,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.citizen_focus.set(directive, enabled);
        }
        self.state.touch_city(id);
    }

    pub fn set_city_culture_border_count(&mut self, id: CityId, value: u16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.culture_border_count = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_culture_fraction(&mut self, id: CityId, value: u8) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.culture_fraction = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_culture_stored(&mut self, id: CityId, value: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.culture_stored = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_erased_building_cards(&mut self, id: CityId, value: BitMask192) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.erased_building_cards = value;
        }
        self.state.local_income(id);
    }

    pub fn set_city_erased_building_percent(
        &mut self,
        id: CityId,
        value: Vec<(c6_rules::DistrictRole, i32)>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.erased_building_percent = value;
        }
        self.state.local_income(id);
    }

    pub fn set_city_erased_consulate_faith(&mut self, id: CityId, value: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.erased_consulate_faith = value;
        }
        self.state.local_income(id);
    }

    pub fn set_city_ever_generated_power(&mut self, id: CityId, value: bool) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.ever_generated_power = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_first_city_at_founding(&mut self, id: CityId, value: bool) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.first_city_at_founding = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_food_fraction(&mut self, id: CityId, value: u8) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.food_fraction = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_food_stored(&mut self, id: CityId, value: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.food_stored = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_founded_turn(&mut self, id: CityId, value: u32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.founded_turn = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_is_original_capital(&mut self, id: CityId, value: bool) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.is_original_capital = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_luxury_amenities(&mut self, id: CityId, value: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.luxury_amenities = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_medici_bank(&mut self, id: CityId, value: Option<BuildingKind>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.medici_bank = value;
        }
        self.state.local_income(id);
    }

    pub fn set_city_military_loyalty(&mut self, id: CityId, value: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.military_loyalty = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_name(&mut self, id: CityId, value: String) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.name = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_next_culture_plot(&mut self, id: CityId, value: Option<PlotId>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.next_culture_plot = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_next_religion(&mut self, id: CityId, value: crate::state::NextReligion) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.next_religion = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_orbital_speed(&mut self, id: CityId, value: u16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.orbital_speed = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_outer_max_hp(&mut self, id: CityId, value: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.outer_max_hp = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_overflow_fraction(&mut self, id: CityId, value: u8) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.overflow_fraction = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_park_amenities(&mut self, id: CityId, value: u16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.park_amenities = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_pending_renewables(
        &mut self,
        id: CityId,
        value: Vec<crate::state::governors::RenewableSource>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.pending_renewables = value;
        }
        self.state.power_changed(id);
    }

    pub fn set_city_power_supplied(&mut self, id: CityId, value: u16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            if city.power_supplied == value {
                return;
            }
            city.power_supplied = value;
        }
        self.state.power_changed(id);
    }

    pub fn set_city_project_yields_q8(&mut self, id: CityId, value: [i32; 4]) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.project_yields_q8 = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_siphoned_gold(&mut self, id: CityId, value: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.siphoned_gold = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_used_project_charge(&mut self, id: CityId, value: bool) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.used_project_charge = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_weariness_amenities(&mut self, id: CityId, value: u16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.weariness_amenities = value;
        }
        self.state.touch_city(id);
    }

    pub fn set_district_completed(&mut self, id: DistrictId, value: bool) {
        if let Some(district) = self.state.districts.get_mut(id) {
            let before = crate::state::reports::SightDistrict::from(&*district);
            district.completed = value;
            self.district_activity(before);
        }
    }

    pub fn set_district_construction_cost(&mut self, id: DistrictId, value: i32) {
        if let Some(district) = self.state.districts.get_mut(id) {
            let city = district.city;
            district.construction_cost = value;
            self.state.touch_city(city);
        }
    }

    pub fn set_district_extra_regional_range(&mut self, id: DistrictId, value: u8) {
        if let Some(district) = self.state.districts.get_mut(id) {
            let city = district.city;
            district.extra_regional_range = value;
            self.state.regional_source(city);
        }
    }

    pub fn set_district_kind(&mut self, id: DistrictId, value: DistrictKind) {
        if let Some(district) = self.state.districts.get_mut(id) {
            let before = crate::state::reports::SightDistrict::from(&*district);
            district.kind = value;
            self.district_activity(before);
        }
    }

    pub fn set_district_max_hp(&mut self, id: DistrictId, value: i16) {
        if let Some(district) = self.state.districts.get_mut(id) {
            let before = crate::state::reports::SightDistrict::from(&*district);
            district.max_hp = value;
            self.district_activity(before);
        }
    }

    pub fn set_district_outer_hp(&mut self, id: DistrictId, value: i16) {
        if let Some(district) = self.state.districts.get_mut(id) {
            let city = district.city;
            district.outer_hp = value;
            self.state.touch_city(city);
        }
    }

    pub fn set_district_outer_max_hp(&mut self, id: DistrictId, value: i16) {
        if let Some(district) = self.state.districts.get_mut(id) {
            let city = district.city;
            district.outer_max_hp = value;
            self.state.touch_city(city);
        }
    }

    pub fn set_district_strikes_remaining(&mut self, id: DistrictId, value: u8) {
        if let Some(district) = self.state.districts.get_mut(id) {
            let city = district.city;
            district.strikes_remaining = value;
            self.state.touch_city(city);
        }
    }

    pub fn change_city_population(&mut self, id: CityId, delta: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            let majority = city.majority_religion();
            city.set_population(
                i32::from(city.population)
                    .saturating_add(delta)
                    .clamp(0, i32::from(u16::MAX)) as u16,
            );
            self.population_changed(id, majority);
        }
    }

    pub fn set_city_building_present(
        &mut self,
        id: CityId,
        kind: c6_core::BuildingKind,
        present: bool,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            if present {
                city.buildings.insert(kind.index());
            } else {
                city.buildings.remove(kind.index());
            }
        }
        self.building_changed(id, kind);
    }

    pub fn set_city_building_pillaged(
        &mut self,
        id: CityId,
        kind: c6_core::BuildingKind,
        pillaged: bool,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            if pillaged {
                city.pillaged_buildings.insert(kind.index());
            } else {
                city.pillaged_buildings.remove(kind.index());
            }
        }
        self.building_changed(id, kind);
    }

    pub fn set_city_building_era(
        &mut self,
        id: CityId,
        kind: c6_core::BuildingKind,
        era: Option<c6_rules::Era>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.building_eras.retain(|&(building, _)| building != kind);
            if let Some(era) = era {
                city.building_eras.push((kind, era));
            }
        }
        self.state.local_income(id);
    }

    pub fn add_city_building_plot(
        &mut self,
        id: CityId,
        kind: c6_core::BuildingKind,
        plot: PlotId,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.building_plots.push((kind, plot));
        }
        self.building_changed(id, kind);
    }

    pub fn set_city_suspended_orders(&mut self, id: CityId, orders: Vec<ProductionOrder>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.suspended = orders;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_rebelled_from(&mut self, id: CityId, owner: Option<PlayerId>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.identity.rebelled_from = owner;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_gifted_from(&mut self, id: CityId, owner: Option<PlayerId>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.identity.gifted_from = owner;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_independent(&mut self, id: CityId, free: Option<Box<FreeCity>>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.identity.independent = free;
        }
        self.state.touch_city(id);
    }

    pub fn take_city_independent(&mut self, id: CityId) -> Option<Box<FreeCity>> {
        let free = self
            .state
            .cities
            .get_mut(id)
            .and_then(|city| city.identity.independent.take());
        self.state.touch_city(id);
        free
    }

    pub fn set_city_independent_retaliation_members(
        &mut self,
        id: CityId,
        members: Option<Vec<UnitId>>,
    ) {
        if let Some(raid) = self
            .state
            .cities
            .get_mut(id)
            .and_then(|c| c.identity.independent.as_mut())
            .and_then(|f| f.retaliation.as_mut())
        {
            raid.members = members;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_independent_retaliation_waiting(
        &mut self,
        id: CityId,
        waiting: Option<UnitId>,
    ) {
        if let Some(raid) = self
            .state
            .cities
            .get_mut(id)
            .and_then(|c| c.identity.independent.as_mut())
            .and_then(|f| f.retaliation.as_mut())
        {
            raid.waiting = waiting;
        }
        self.state.touch_city(id);
    }

    pub fn clear_city_independent_retaliation(&mut self, id: CityId) {
        if let Some(raid) = self
            .state
            .cities
            .get_mut(id)
            .and_then(|c| c.identity.independent.as_mut())
            .and_then(|f| f.retaliation.as_mut())
        {
            raid.cancelled = true;
            raid.waiting = None;
            raid.members = Some(Vec::new());
        }
        self.state.touch_city(id);
    }

    pub fn set_city_independent_retaliation(
        &mut self,
        id: CityId,
        retaliation: Option<Retaliation>,
    ) {
        if let Some(free) = self
            .state
            .cities
            .get_mut(id)
            .and_then(|c| c.identity.independent.as_mut())
        {
            free.retaliation = retaliation;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_engineer_appeal(&mut self, id: CityId, appeal: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.engineers.appeal = appeal;
        }
        self.state.owned_yields(&[id]);
    }

    pub fn set_city_engineer_districts(&mut self, id: CityId, districts: u8) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.engineers.districts = districts;
        }
        self.state.local_income(id);
    }
    pub fn set_city_engineer_happiness_yields(&mut self, id: CityId, enabled: bool) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.engineers.happiness_yields = enabled;
        }
        self.state.local_income(id);
    }

    pub fn adjust_city_military_loyalty(&mut self, id: CityId, amount: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.military_loyalty += amount;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_power_demand(&mut self, id: CityId) {
        let rules = self.state.rules();
        if let Some(city) = self.state.cities.get_mut(id) {
            // A repaired consumer can rejoin the dispatch list without changing
            // the numeric load. Re-evaluate its regional output in that case.
            city.refresh_power_demand(rules);
        }
        self.state.power_changed(id);
    }

    pub fn set_city_combat_and_occupation(
        &mut self,
        id: CityId,
        hp: i16,
        previous: Option<PlayerId>,
        occupied: bool,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.hp = hp;
            city.owner_before_occupation = previous;
            city.occupied = occupied;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_project_yield(&mut self, id: CityId, index: usize, amount: i32) {
        if let Some(city) = self.state.cities.get_mut(id)
            && let Some(slot) = city.project_yields_q8.get_mut(index)
        {
            *slot = amount;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_initiated(&mut self, id: CityId, religion: ReligionId) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.set_initiated(religion);
        }
        self.state.touch_city(id);
    }

    pub fn set_city_power_consumer_changed(&mut self, id: CityId, kind: c6_core::BuildingKind) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.power_consumer_changed(kind);
        }
        self.state.power_changed(id);
    }

    pub fn adjust_city_growth_rounding(&mut self, id: CityId, amount: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.growth_rounding_q8 += amount;
        }
        self.state.touch_city(id);
    }

    pub fn add_district_regional_effect(
        &mut self,
        id: DistrictId,
        range: u8,
        production: u8,
        entertainment: u8,
    ) {
        if let Some(d) = self.state.districts.get_mut(id) {
            d.extra_regional_range += range;
            d.extra_regional_production += production;
            d.extra_regional_entertainment += entertainment;
            let host = d.city;
            self.state.regional_source(host);
        }
    }

    pub fn set_city_order_progress_only(&mut self, id: CityId, index: usize, progress: i32) {
        if let Some(c) = self.state.cities.get_mut(id)
            && let Some(o) = c.queue.get_mut(index)
        {
            o.progress = progress;
        }
        self.state.touch_city(id);
    }
    pub fn set_city_order_fraction(&mut self, id: CityId, index: usize, fraction: u8) {
        if let Some(c) = self.state.cities.get_mut(id)
            && let Some(o) = c.queue.get_mut(index)
        {
            o.fraction = fraction;
        }
        self.state.touch_city(id);
    }
    pub fn set_city_order_item(
        &mut self,
        id: CityId,
        index: usize,
        item: crate::state::ProductionItem,
    ) {
        if let Some(c) = self.state.cities.get_mut(id)
            && let Some(o) = c.queue.get_mut(index)
        {
            o.item = item;
        }
        self.prune_construction_requests(id);
        self.state.queue_changed(id);
    }
    pub fn set_city_trading_post_index(&mut self, id: CityId, index: usize, has_post: bool) {
        self.set_city_trading_post(id, PlayerId::from_index(index), has_post);
    }
    pub fn clear_city_works(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.works.clear();
        }
        self.state.local_income(id);
    }
    pub fn add_city_venue(&mut self, id: CityId, venue: crate::state::works::Venue) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.venues.push(venue);
        }
        self.state.local_income(id);
    }
    pub fn clear_city_workers(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.worked_plots.clear();
        }
        self.state.refresh_workers(id);
    }
    pub fn add_city_worker(&mut self, id: CityId, plot: PlotId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.worked_plots.push(plot);
        }
        self.state.refresh_workers(id);
    }

    pub fn set_city_rejected_independence(&mut self, id: CityId, player: PlayerId, rejected: bool) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if rejected {
                c.identity.rejected.insert(player.index());
            } else {
                c.identity.rejected.remove(player.index());
            }
        }
        self.state.touch_city(id);
    }
    pub fn add_city_trading_bonus(&mut self, id: CityId, amount: u8) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.incoming_trade_bonuses += amount;
        }
        self.state.touch_city(id);
        self.state.refresh_city_trade(id);
    }

    pub fn set_city_identity_accumulated(&mut self, id: CityId, values: Vec<(PlayerId, i64)>) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.identity.accumulated = values;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_combat_state(
        &mut self,
        id: CityId,
        hp: i16,
        outer_hp: i16,
        outer_max_hp: i16,
        strikes: u8,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.hp = hp;
            c.outer_hp = outer_hp;
            c.outer_max_hp = outer_max_hp;
            c.strikes_remaining = strikes;
        }
        self.state.touch_city(id);
    }

    pub fn set_city_population_and_food(&mut self, id: CityId, population: u16, food: i32) {
        if let Some(c) = self.state.cities.get_mut(id) {
            let majority = c.majority_religion();
            c.set_population(population);
            c.food_stored = food;
            self.population_changed(id, majority);
        }
    }

    pub fn set_city_liberation(
        &mut self,
        id: CityId,
        hp: i16,
        liberator: PlayerId,
        recipient: PlayerId,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.hp = hp;
            c.identity.liberator = Some(liberator);
            c.owner_before_occupation = Some(recipient);
        }
        self.state.touch_city(id);
    }
    pub fn set_city_free_city_independence(&mut self, id: CityId, player: PlayerId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.identity.rejected.insert(player.index());
            c.identity.accumulated.retain(|&(p, _)| p != player);
        }
        self.state.touch_city(id);
    }

    pub fn set_city_order_near_complete(&mut self, id: CityId, remaining: i32) {
        if let Some(c) = self.state.cities.get_mut(id)
            && let Some(o) = c.queue.first_mut()
        {
            o.progress = o.cost.saturating_sub(remaining);
        }
        self.state.touch_city(id);
    }
    pub fn change_city_industry_rounding(&mut self, id: CityId, military: bool, amount: i32) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if military {
                c.industry_rounding.military += amount
            } else {
                c.industry_rounding.civilian += amount
            }
        }
        self.state.touch_city(id);
    }
    pub fn add_city_border_count(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.culture_border_count = c.culture_border_count.saturating_add(1);
        }
        self.state.touch_city(id);
    }

    pub fn damage_city_outer_hp(&mut self, id: CityId, damage: i16) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.outer_hp = c.outer_hp.saturating_sub(damage);
        }
        self.state.touch_city(id);
    }
    pub fn damage_district_outer_hp(&mut self, id: DistrictId, damage: i16) {
        if let Some(d) = self.state.districts.get_mut(id) {
            d.outer_hp = d.outer_hp.saturating_sub(damage);
            let host = d.city;
            self.state.touch_city(host);
        }
    }

    pub fn take_city_faiths_for_replacement(
        &mut self,
        id: CityId,
        first: bool,
        population: u16,
        conversion: Option<ReligionId>,
    ) -> Vec<crate::state::CityFaith> {
        let faiths = if let Some(c) = self.state.cities.get_mut(id) {
            if let Some(religion) = conversion {
                c.add_pressure_q8(religion, c.pressure_needed_q8(religion).saturating_mul(2));
            }
            let faiths = std::mem::take(&mut c.faiths);
            c.luxury_amenities = 0;
            c.park_amenities = 0;
            c.weariness_amenities = 0;
            c.wonder_amenities = 0;
            c.engineers = Default::default();
            c.first_city_at_founding = first;
            c.set_population(population);
            c.citizen_focus = crate::state::entities::CitizenFocus::default();
            c.locked_plots.clear();
            c.worked_plots.clear();
            faiths
        } else {
            Vec::new()
        };
        self.state.city_tables(id);
        self.state.owned_yields(&[id]);
        self.state.refresh_city_trade(id);
        faiths
    }

    pub fn restore_city_replacement_territory(
        &mut self,
        id: CityId,
        districts: Vec<DistrictId>,
        buildings: c6_core::BitMask128,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.districts = districts;
            c.buildings = buildings;
        }
        self.replacement_structures(id);
    }

    pub fn reset_city_after_transfer(&mut self, id: CityId, loyalty: i16) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.loyalty = loyalty;
            c.identity.transfer = None;
            c.incoming_trade_bonuses = 0;
            c.military_loyalty = 0;
            c.siphoned_gold = 0;
            c.food_stored = 0;
            c.food_fraction = 0;
            c.growth_rounding_q8 = 0;
            c.industry_rounding = Default::default();
            c.culture_stored = 0;
            c.culture_fraction = 0;
            c.culture_border_count = 0;
            c.next_culture_plot = None;
            c.orbital_speed = 0;
            c.construction_rounding = Default::default();
            c.project_rounding = Default::default();
            c.terrestrial_lasers = 0;
            c.ever_generated_power = false;
            c.project_yields_q8 = [0; 4];
            c.used_project_charge = false;
            c.strikes_remaining = 0;
            c.power_supplied = 0;
            c.free_power_at_dispatch = 0;
            c.queue.clear();
            c.construction_requests.clear();
            c.previous_production = None;
            c.suspended.clear();
            c.zoning.clear();
            c.building_plots
                .retain(|(k, _)| c.buildings.contains(k.index()));
            c.overflow_fraction = 0;
            c.production_overflow = 0;
            c.production_salvage = 0;
        }
        self.state.city_tables(id);
        self.state.owned_yields(&[id]);
        self.state.refresh_city_trade(id);
    }

    pub fn set_city_replacement_center(
        &mut self,
        id: CityId,
        district: Option<DistrictId>,
    ) -> (Vec<DistrictId>, c6_core::BitMask128) {
        let result = if let Some(c) = self.state.cities.get_mut(id) {
            (
                std::mem::replace(&mut c.districts, district.into_iter().collect()),
                std::mem::replace(&mut c.buildings, c6_core::BitMask128::EMPTY),
            )
        } else {
            (Vec::new(), c6_core::BitMask128::EMPTY)
        };
        self.replacement_structures(id);
        result
    }

    pub fn remove_city_renewable(
        &mut self,
        id: CityId,
        source: crate::state::governors::RenewableSource,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.pending_renewables.retain(|&s| s != source);
        }
        self.state.power_changed(id);
    }

    pub fn adjust_city_foreign_route_traffic(&mut self, id: CityId, adding: bool) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.foreign_routes_passing_through = if adding {
                c.foreign_routes_passing_through + 1
            } else {
                c.foreign_routes_passing_through.saturating_sub(1)
            };
        }
        self.state.touch_city(id);
    }
    pub fn keep_city_accession(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if c.identity.rebelled_from.take().is_some() {
                c.identity.accumulated.clear();
                c.identity.rejected = Default::default();
            }
            c.identity.gifted_from = None;
        }
        self.state.touch_city(id);
    }
    pub fn set_city_occupation_state(&mut self, id: CityId, previous: PlayerId, occupied: bool) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.owner_before_occupation = Some(previous);
            c.occupied = occupied;
        }
        self.state.touch_city(id);
    }
    pub fn apply_city_power_load(&mut self, id: CityId, demand: u16, supplied: u16, free: u16) {
        let Some(c) = self.state.cities.get_mut(id) else {
            return;
        };
        if c.power_demand == demand
            && c.power_supplied == supplied
            && c.free_power_at_dispatch == free
        {
            return;
        }
        c.power_demand = demand;
        c.power_supplied = supplied;
        c.free_power_at_dispatch = free;
        self.state.power_changed(id);
    }
    pub fn set_city_dispatch_power(&mut self, id: CityId, supplied: u16, free: u16) {
        let Some(c) = self.state.cities.get_mut(id) else {
            return;
        };
        if c.power_supplied == supplied && c.free_power_at_dispatch == free {
            return;
        }
        c.power_supplied = supplied;
        c.free_power_at_dispatch = free;
        self.state.power_changed(id);
    }
    pub fn set_city_identity_independent(&mut self, id: CityId, free: Option<Box<FreeCity>>) {
        self.set_city_independent(id, free);
    }
    pub fn set_city_identity_rebelled_from(&mut self, id: CityId, player: Option<PlayerId>) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.identity.rebelled_from = player;
        }
        self.state.touch_city(id);
    }
    pub fn set_city_identity_gifted_from(&mut self, id: CityId, player: Option<PlayerId>) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.identity.gifted_from = player;
        }
        self.state.touch_city(id);
    }
    pub fn set_city_identity_trend(&mut self, id: CityId, trend: LoyaltyTrend) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.identity.trend = trend;
        }
        self.state.touch_city(id);
    }

    pub fn record_city_building_pillage(&mut self, id: CityId, kind: BuildingKind) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.full_cost_repairs.insert(kind.index());
            city.repair_plots.retain(|&(building, _)| building != kind);
            if city
                .barrier_repair_credit
                .is_some_and(|(building, _)| building == kind)
            {
                city.barrier_repair_credit = None;
            }
        }
        self.state.touch_city(id);
    }

    pub(crate) fn reorder_city_queue(&mut self, id: CityId, from: usize, to: usize, swap: bool) {
        let queue = &mut self.state.cities.get_mut(id).unwrap().queue;
        if swap {
            queue.swap(from, to);
        } else {
            let order = queue.remove(from);
            queue.insert(to, order);
        }
        self.state.queue_changed(id);
    }

    pub fn apply_city_loyalty_tick(
        &mut self,
        id: CityId,
        trend: LoyaltyTrend,
        delta: i32,
        floor: i32,
        free: bool,
        mut totals: [i64; 64],
        newcomers: Vec<PlayerId>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            let full = city.loyalty == 100;
            city.identity.trend = trend;
            city.change_loyalty_q8(delta);
            if city.loyalty_q8() < floor * 256 {
                city.set_loyalty_q8(floor * 256);
            }
            if free {
                for (player, value) in &mut city.identity.accumulated {
                    *value = (*value + totals[player.index()]).max(0);
                }
                for player in newcomers {
                    let amount = std::mem::take(&mut totals[player.index()]);
                    if amount != 0 && !city.identity.rejected.contains(player.index()) {
                        if let Some((_, value)) = city
                            .identity
                            .accumulated
                            .iter_mut()
                            .find(|(id, _)| *id == player)
                        {
                            *value = (*value + amount).max(0);
                        } else if amount > 0 {
                            city.identity.accumulated.push((player, amount));
                        }
                    }
                }
            }
            self.loyalty_changed(id, full, delta != 0 || floor != 0);
        }
    }

    pub fn set_city_identity_inherited_urban_defenses(&mut self, id: CityId, amount: i16) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.identity.inherited_urban_defenses = amount;
        }
        self.state.touch_city(id);
    }
    pub fn add_city_wonder_amenities(&mut self, id: CityId, amount: u8) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.wonder_amenities = c.wonder_amenities.saturating_add(amount);
        }
        self.state.touch_city(id);
    }

    pub fn suspend_city_order(&mut self, id: CityId, order: ProductionOrder) {
        if let Some(c) = self.state.cities.get_mut(id) {
            debug_assert!(
                !c.suspended
                    .iter()
                    .any(|o| o.item.shares_progress(order.item))
            );
            c.suspended.push(order);
        }
        self.state.touch_city(id);
    }
    pub fn resume_city_front(&mut self, id: CityId, saved: Option<usize>, queued: Option<usize>) {
        if let Some(c) = self.state.cities.get_mut(id) {
            let pending = if let Some(i) = saved {
                Some(c.suspended.swap_remove(i))
            } else if let Some(i) = queued {
                let pending = c.queue[i];
                c.queue[i].progress = 0;
                c.queue[i].fraction = 0;
                Some(pending)
            } else {
                None
            };
            if let Some(pending) = pending {
                c.queue[0].progress = pending.progress;
                c.queue[0].fraction = pending.fraction;
            }
        }
        self.state.touch_city(id);
    }
    pub fn prepare_city_order(
        &mut self,
        id: CityId,
        mut order: ProductionOrder,
        request: Option<crate::state::ConstructionRequest>,
        index: usize,
        replace: bool,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if let Some(i) = c
                .suspended
                .iter()
                .position(|o| o.item.shares_progress(order.item))
            {
                let saved = c.suspended.swap_remove(i);
                order.progress = saved.progress;
                order.fraction = saved.fraction;
            }
            c.construction_requests
                .retain(|req| !req.matches(order.item));
            if let Some(request) = request {
                c.construction_requests.push(request);
            }
            if c.queue.is_empty() {
                c.previous_production = None;
            }
            if replace {
                c.queue[index] = order;
            } else {
                c.queue.insert(index, order);
            }
            self.prune_construction_requests(id);
        }
        self.state.queue_changed(id);
    }

    pub fn credit_city_order_overflow(&mut self, id: CityId, progress: i32, fraction: u8) {
        if let Some(c) = self.state.cities.get_mut(id) {
            let fraction = c.overflow_fraction + fraction;
            c.production_overflow = c
                .production_overflow
                .saturating_add(progress)
                .saturating_add(i32::from(fraction / 64));
            c.overflow_fraction = fraction % 64;
        }
        self.state.touch_city(id);
    }
    pub fn mark_city_full_cost_repair(&mut self, id: CityId, kind: BuildingKind) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.full_cost_repairs.insert(kind.index());
        }
        self.state.touch_city(id);
    }
    pub fn clear_city_building_repair_plot(&mut self, id: CityId, kind: BuildingKind) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.repair_plots.retain(|&(k, _)| k != kind);
        }
        self.state.touch_city(id);
    }
    pub fn add_district_repair_air_slots(&mut self, id: DistrictId, amount: i32) {
        if let Some(d) = self.state.districts.get_mut(id) {
            d.repair_air_slots += amount;
        }
        if let Some(d) = self.state.districts.get(id) {
            let host = d.city;
            self.state.touch_city(host);
        }
    }
    pub fn repair_district(&mut self, id: DistrictId) {
        if let Some(d) = self.state.districts.get_mut(id) {
            let before = crate::state::reports::SightDistrict::from(&*d);
            d.pillaged = false;
            d.suspended_progress = 0;
            d.suspended_fraction = 0;
            self.district_activity(before);
        }
    }
    pub fn remove_city_zoning_site(&mut self, id: CityId, district: DistrictId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.zoning.retain(|&site| site != district);
        }
        self.state.touch_city(id);
    }

    pub fn set_city_plot_lock_count(&mut self, id: CityId, plot: PlotId, count: u8) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.locked_plots.retain(|&p| p != plot);
            c.locked_plots
                .extend(std::iter::repeat_n(plot, count as usize));
        }
        self.state.touch_city(id);
    }

    pub fn add_city_zoning_site(&mut self, id: CityId, district: DistrictId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.zoning.push(district);
        }
        self.state.touch_city(id);
    }
    pub fn clear_city_zoning_site(
        &mut self,
        id: CityId,
        district: DistrictId,
        queued: Option<usize>,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.zoning.retain(|&i| i != district);
            if let Some(i) = queued {
                c.queue[i].progress = 0;
                c.queue[i].fraction = 0;
            }
        }
        self.state.touch_city(id);
    }
    pub fn activate_city_zoning_order(
        &mut self,
        id: CityId,
        district: DistrictId,
        order: ProductionOrder,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.zoning.push(district);
            c.queue[0] = order;
        }
        self.state.queue_changed(id);
    }

    pub fn set_city_suspended_order_cost(&mut self, id: CityId, index: usize, cost: i32) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.suspended[index].cost = cost;
        }
        self.state.touch_city(id);
    }
    pub fn plan_city_building_site(
        &mut self,
        id: CityId,
        kind: BuildingKind,
        plot: PlotId,
        replaced: Option<BuildingKind>,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if let Some(old) = replaced {
                c.building_plots.retain(|&(k, _)| k != old);
            }
            if c.has_building(kind) {
                c.repair_plots.push((kind, plot));
            } else {
                c.building_plots.push((kind, plot));
            }
        }
        self.state.touch_city(id);
    }
    pub fn clear_city_building_plot(&mut self, id: CityId, kind: BuildingKind) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.building_plots.retain(|&(other, _)| other != kind);
        }
        self.building_changed(id, kind);
    }
    pub fn remove_city_orders_for_purchase(
        &mut self,
        id: CityId,
        item: crate::state::ProductionItem,
        interrupted: bool,
    ) -> bool {
        let changed = if let Some(c) = self.state.cities.get_mut(id) {
            let advance = interrupted || c.active_order().is_some_and(|o| o.item == item);
            if interrupted && !c.queue.is_empty() {
                c.queue.remove(0);
            }
            c.queue.retain(|o| o.item != item);
            c.suspended.retain(|o| o.item != item);
            advance
        } else {
            false
        };
        self.prune_construction_requests(id);
        self.state.queue_changed(id);
        changed
    }

    pub fn prepend_city_order(&mut self, id: CityId, order: ProductionOrder) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if c.queue.is_empty() {
                c.previous_production = None;
            }
            c.queue.insert(0, order);
        }
        self.state.queue_changed(id);
    }
    pub fn transfer_city_order_progress(&mut self, id: CityId, source: ProductionOrder) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if let Some(copy) = c
                .queue
                .iter_mut()
                .find(|o| o.item.shares_progress(source.item))
            {
                copy.progress = source.progress;
                copy.fraction = source.fraction;
            } else {
                c.suspended.push(source);
            }
        }
        self.state.touch_city(id);
    }
    pub fn set_city_progress_for_item(
        &mut self,
        id: CityId,
        item: crate::state::ProductionItem,
        progress: i32,
        fraction: u8,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if let Some(copy) = c
                .queue
                .iter_mut()
                .chain(&mut c.suspended)
                .find(|o| o.item.shares_progress(item))
            {
                copy.progress = progress;
                copy.fraction = fraction;
            }
        }
        self.state.touch_city(id);
    }
    pub fn resize_city_outer_walls(&mut self, id: CityId, capacity: i16) {
        if let Some(c) = self.state.cities.get_mut(id) {
            let damage = c.outer_max_hp - c.outer_hp;
            c.outer_max_hp = capacity;
            c.outer_hp = (capacity - damage).max(0);
        }
        self.state.touch_city(id);
    }
    pub fn resize_district_outer_walls(&mut self, id: DistrictId, capacity: i16) {
        if let Some(d) = self.state.districts.get(id).copied() {
            let hp = crate::combat::district_outer_hp(&d, capacity);
            self.set_district_outer_walls(id, hp, capacity);
        }
    }
    pub fn repair_city_outer_walls(&mut self, id: CityId, amount: i16, capacity: i16) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.outer_hp = c.outer_hp.saturating_add(amount).min(capacity);
        }
        self.state.touch_city(id);
    }
    pub fn repair_district_outer_walls(&mut self, id: DistrictId, amount: i16, capacity: i16) {
        if let Some(d) = self.state.districts.get_mut(id) {
            let damage = (d.outer_max_hp - d.outer_hp - amount).max(0);
            d.outer_max_hp = capacity;
            d.outer_hp = (capacity - damage).max(0);
        }
        if let Some(d) = self.state.districts.get(id) {
            let host = d.city;
            self.state.touch_city(host);
        }
    }

    pub fn finish_city_district_order(
        &mut self,
        id: CityId,
        previous: Option<crate::state::PreviousProduction>,
        overflow: (i32, u8),
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if !c.queue.is_empty() {
                c.queue.remove(0);
            }
            c.previous_production = previous;
            c.production_overflow = overflow.0;
            c.overflow_fraction = overflow.1;
        }
        self.prune_construction_requests(id);
        self.state.queue_changed(id);
    }
    pub fn clear_city_production_overflow(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.production_overflow = 0;
            c.overflow_fraction = 0;
        }
        self.state.touch_city(id);
    }
    pub fn add_city_production_overflow(&mut self, id: CityId, amount: i64) {
        if let Some(c) = self.state.cities.get_mut(id) {
            let (whole, fraction) = c6_core::Precise(
                c6_core::Precise::from_parts(c.production_overflow, c.overflow_fraction).0 + amount,
            )
            .clamped_parts(0);
            c.production_overflow = whole;
            c.overflow_fraction = fraction;
        }
        self.state.touch_city(id);
    }
    pub fn settle_city_production_credit(
        &mut self,
        id: CityId,
        conversion: Option<(c6_rules::ProjectYield, i32)>,
        zoning: bool,
        carry: (i32, u8),
        previous: Option<Option<crate::state::PreviousProduction>>,
        cost: i32,
        progress: i64,
        repair: bool,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if let Some((kind, amount)) = conversion {
                let slot = &mut c.project_yields_q8[kind as usize];
                *slot = slot.saturating_add(amount);
            }
            c.production_overflow = if zoning { 0 } else { carry.0 };
            c.overflow_fraction = if zoning { 0 } else { carry.1 };
            if let Some(previous) = previous {
                c.previous_production = previous;
                if !c.queue.is_empty() {
                    c.queue.remove(0);
                }
            } else if let Some(order) = c.queue.first_mut() {
                order.cost = cost;
                let (whole, fraction) = if repair {
                    (0, 0)
                } else {
                    c6_core::Precise(progress).clamped_parts(i32::MIN)
                };
                order.progress = whole;
                order.fraction = fraction;
            }
        }
        self.prune_construction_requests(id);
        self.state.queue_changed(id);
    }
    pub fn pop_city_order_and_clear_overflow(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if !c.queue.is_empty() {
                c.queue.remove(0);
            }
            c.production_overflow = 0;
            c.overflow_fraction = 0;
        }
        self.prune_construction_requests(id);
        self.state.queue_changed(id);
    }

    pub fn add_city_production_salvage(&mut self, id: CityId, amount: i32) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.production_salvage = c.production_salvage.saturating_add(amount);
        }
        self.state.touch_city(id);
    }
    pub fn apply_city_production_salvage(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.project_yields_q8 = [0; 4];
            c.production_overflow = c
                .production_overflow
                .saturating_add(std::mem::take(&mut c.production_salvage));
        }
        self.state.touch_city(id);
    }
    pub fn clear_city_congress_plant(&mut self, id: CityId, kind: BuildingKind) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if c.has_building(kind) {
                c.repair_plots.retain(|&(k, _)| k != kind);
                c.full_cost_repairs.insert(kind.index());
            } else {
                c.building_plots.retain(|&(k, _)| k != kind);
            }
        }
        self.state.local_income(id);
    }
    pub fn remove_city_district_dependencies(&mut self, id: CityId, dependent: BitMask128) {
        if let Some(c) = self.state.cities.get_mut(id) {
            for i in c.pillaged_buildings.iter_ones() {
                if dependent.contains(i) {
                    c.full_cost_repairs.insert(i);
                }
            }
            c.repair_plots
                .retain(|&(k, _)| !dependent.contains(k.index()));
            c.building_plots.retain(|&(k, _)| {
                c.buildings.contains(k.index()) || !dependent.contains(k.index())
            });
        }
        self.state.touch_city(id);
    }
    pub fn adjust_city_kilwa_rounding(&mut self, id: CityId, infrastructure: bool, amount: i32) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if infrastructure {
                c.construction_rounding.kilwa_infrastructure += amount;
            } else {
                c.construction_rounding.kilwa_units += amount;
            }
        }
        self.state.touch_city(id);
    }
}

impl WorldMut<'_> {
    pub(super) fn prune_construction_requests(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.construction_requests
                .retain(|req| c.queue.iter().any(|o| req.matches(o.item)));
        }
    }

    pub(super) fn district_activity(&mut self, previous: crate::state::reports::SightDistrict) {
        use crate::visibility::units::geometry::{Edit, preserve};
        let d = self.state.districts.get(previous.id).unwrap();
        let (city, plot) = (d.city, d.plot);
        let active = d.completed && !d.pillaged;
        let damaged = previous.active && d.pillaged;
        if (active != previous.active || (d.completed && !previous.completed))
            && let Some(c) = self.state.cities.get(city)
        {
            self.state
                .players
                .get_mut(c.owner)
                .unwrap()
                .refresh_specialties(city);
        }
        if damaged {
            self.pillage_incident(plot);
        }
        preserve(self, Edit::District(plot));
        self.district_site_changed(city, plot);
    }
}

impl WorldMut<'_> {
    pub fn append_city_order(&mut self, id: CityId, order: ProductionOrder) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.queue.push(order);
        }
        self.state.queue_changed(id);
    }

    pub fn set_city_production_overflow_stored(&mut self, id: CityId, stored: i32) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.production_overflow = stored;
        }
        self.state.touch_city(id);
    }

    pub fn clear_city_faiths(&mut self, id: CityId) {
        self.set_city_faiths(id, Vec::new());
    }
}

impl WorldMut<'_> {
    pub fn add_city_building_locations(
        &mut self,
        id: CityId,
        locations: impl IntoIterator<Item = (c6_core::BuildingKind, PlotId)>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.building_plots.extend(locations);
        }
        self.state.regional_source(id);
        self.state.owned_yields(&[id]);
    }

    pub fn add_city_works(
        &mut self,
        id: CityId,
        works: impl IntoIterator<Item = crate::state::works::Work>,
    ) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.works.extend(works);
        }
        self.state.local_income(id);
    }
}

impl WorldMut<'_> {
    pub fn initiate_city_majority(&mut self, id: CityId) -> Option<ReligionId> {
        let result = self
            .state
            .cities
            .get_mut(id)
            .and_then(|city| city.initiate_majority());
        self.state.touch_city(id);
        result
    }
}

impl WorldMut<'_> {
    pub fn add_city_identity_accumulated(&mut self, id: CityId, player: PlayerId, amount: i64) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.identity.accumulated.push((player, amount));
        }
        self.state.touch_city(id);
    }
}

impl WorldMut<'_> {
    pub fn add_city_work(&mut self, id: CityId, work: crate::state::works::Work) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.works.push(work);
        }
        self.state.local_income(id);
    }

    pub fn append_city_suspended_order(&mut self, id: CityId, order: ProductionOrder) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.suspended.push(order);
        }
        self.state.touch_city(id);
    }
}

impl WorldMut<'_> {
    pub fn set_city_inherited_urban_defenses(&mut self, id: CityId, amount: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.identity.inherited_urban_defenses = amount;
        }
        self.state.touch_city(id);
    }
}
impl WorldMut<'_> {
    pub fn set_city_identity_liberator(&mut self, id: CityId, liberator: Option<PlayerId>) {
        self.state.cities.get_mut(id).unwrap().identity.liberator = liberator;
        self.state.touch_city(id);
    }
}
