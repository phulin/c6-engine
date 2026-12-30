use super::*;
use crate::state::ProductionOrder;

impl WorldMut<'_> {
    pub fn set_city_hit_points(&mut self, id: CityId, hp: i16, outer_hp: i16) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.hp = hp;
            city.outer_hp = outer_hp;
        }
        self.state.touch_city(id);
    }

    pub fn apply_district_hit(
        &mut self,
        id: DistrictId,
        turn: u32,
        repair_cooldown: bool,
        hp: i16,
        outer_hp: i16,
        outer_max_hp: i16,
    ) {
        if let Some(district) = self.state.districts.get_mut(id) {
            if repair_cooldown {
                district.last_damage_turn = Some(turn);
            }
            district.hp = hp;
            district.outer_hp = outer_hp;
            district.outer_max_hp = outer_max_hp;
            let host = district.city;
            self.state.touch_city(host);
        }
    }

    pub fn pillage_district_from_blast(&mut self, id: DistrictId, capacity: i16) {
        if let Some(district) = self.state.districts.get_mut(id) {
            let before = crate::state::reports::SightDistrict::from(&*district);
            district.pillaged = true;
            district.hp = 0;
            district.outer_hp = 0;
            if district.max_hp > 0 {
                district.outer_max_hp = capacity;
            }
            self.district_activity(before);
        }
    }

    pub fn destroy_city_from_blast(&mut self, id: CityId) -> Vec<ProductionOrder> {
        let orders = if let Some(city) = self.state.cities.get_mut(id) {
            city.hp = 0;
            city.outer_hp = 0;
            std::mem::take(&mut city.queue)
        } else {
            Vec::new()
        };
        self.prune_construction_requests(id);
        self.state.queue_changed(id);
        orders
    }
}
