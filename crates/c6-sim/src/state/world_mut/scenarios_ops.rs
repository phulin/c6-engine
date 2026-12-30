//! Named player-state writes used by simulation code and scenario setup.
use super::WorldMut;
use c6_core::{CivicKind, GovernmentKind, PlayerId, PolicyKind, ResourceKind, TechKind};
use c6_rules::{CityState, Difficulty};
impl WorldMut<'_> {
    pub fn complete_tech(&mut self, id: PlayerId, value: TechKind) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .complete_tech(value);
        self.refresh_player_effects(id);
    }
    pub fn complete_civic(&mut self, id: PlayerId, value: CivicKind) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .complete_civic(value);
        self.refresh_player_effects(id);
    }

    pub fn extend_active_policies(
        &mut self,
        id: PlayerId,
        value: impl IntoIterator<Item = PolicyKind>,
    ) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .active_policies_mut()
            .extend(value);
        self.refresh_player_effects(id);
    }

    pub fn set_city_state_identity(&mut self, id: PlayerId, value: Option<CityState>) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .city_state = value;
        self.refresh_player_effects(id);
    }

    pub fn set_diplomatic_victory_points(&mut self, id: PlayerId, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .diplomatic_victory_points = value;
        self.state.touch_player(id);
    }

    pub fn set_resource_stock(&mut self, id: PlayerId, kind: ResourceKind, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .strategic_stock[kind.index()] = value;
        self.state.touch_player(id);
    }
    pub fn change_resource_stock(&mut self, id: PlayerId, kind: ResourceKind, value: i32) {
        let p = self.state.players.get_mut(id).expect("live player");
        p.strategic_stock[kind.index()] = p.strategic_stock[kind.index()].saturating_add(value);
        self.state.touch_player(id);
    }

    pub fn set_power_fuel(&mut self, id: PlayerId, value: Vec<(ResourceKind, i32)>) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .power_fuel = value;
        self.state.touch_player(id);
    }
    pub fn set_highest_melee_strength(&mut self, id: PlayerId, value: i16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .highest_melee_strength = value;
        self.state.touch_player(id);
    }
    pub fn set_highest_ranged_strength(&mut self, id: PlayerId, value: i16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .highest_ranged_strength = value;
        self.state.touch_player(id);
    }
    pub fn set_military_strength_without_gold(&mut self, id: PlayerId, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .military_strength_without_gold = value;
        self.state.touch_player(id);
    }
    pub fn set_policy_unlocked(&mut self, id: PlayerId, value: bool) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .policy_unlocked_this_turn = value;
        self.refresh_player_effects(id);
    }

    pub fn set_start_plot(&mut self, id: PlayerId, value: Option<c6_core::PlotId>) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .start_plot = value;
        self.state.touch_player(id);
    }
    pub fn grant_unique_unit_index(&mut self, id: PlayerId, index: usize) -> bool {
        let inserted = self
            .state
            .players
            .get_mut(id)
            .expect("live player")
            .unique_units
            .insert(index);
        self.refresh_player_effects(id);
        inserted
    }
    pub fn set_unique_district_index(&mut self, id: PlayerId, index: usize, value: bool) {
        let p = self.state.players.get_mut(id).expect("live player");
        if value {
            p.unique_districts.insert(index)
        } else {
            p.unique_districts.remove(index)
        };
        self.refresh_player_effects(id);
    }
    pub fn set_unique_building_index(&mut self, id: PlayerId, index: usize, value: bool) {
        let p = self.state.players.get_mut(id).expect("live player");
        if value {
            p.unique_buildings.insert(index)
        } else {
            p.unique_buildings.remove(index)
        };
        self.refresh_player_effects(id);
    }
    pub fn reveal_resource(&mut self, id: PlayerId, kind: ResourceKind) -> bool {
        let inserted = self
            .state
            .players
            .get_mut(id)
            .expect("live player")
            .revealed_resources
            .insert(kind.index());
        self.refresh_player_effects(id);
        inserted
    }

    pub fn set_expedition_distance(&mut self, id: PlayerId, value: u16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .space
            .expedition_distance = value;
        self.state.touch_player(id);
    }
    pub fn set_lagrange_lasers(&mut self, id: PlayerId, value: u16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .space
            .lagrange_lasers = value;
        self.state.touch_player(id);
    }
    pub fn save_player_score(&mut self, id: PlayerId, turn: u32, score: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .save_score(turn, score);
        self.state.touch_player(id);
    }

    pub fn enable_tech_boost(&mut self, id: PlayerId, index: usize) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .tech_boosts
            .insert(index);
        self.state.touch_player(id);
    }
    pub fn set_repeated_techs(&mut self, id: PlayerId, value: u32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .repeated_techs = value;
        self.state.touch_player(id);
    }
    pub fn set_repeated_civics(&mut self, id: PlayerId, value: u32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .repeated_civics = value;
        self.state.touch_player(id);
    }
    pub fn set_launched_inquisition(&mut self, id: PlayerId, value: bool) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .launched_inquisition = value;
        self.state.touch_player(id);
    }

    pub fn set_tech_progress(&mut self, id: PlayerId, index: usize, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .tech_progress[index] = value;
        self.state.touch_player(id);
    }
    pub fn set_civic_progress(&mut self, id: PlayerId, index: usize, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .civic_progress[index] = value;
        self.state.touch_player(id);
    }
    pub fn set_tourism_last_domestic(&mut self, id: PlayerId, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .tourism
            .last_domestic = value;
        self.state.touch_player(id);
    }

    pub fn set_tourism_last_visitors(&mut self, id: PlayerId, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .tourism
            .last_visitors = value;
        self.state.touch_player(id);
    }
    pub fn set_tourism_flow_visitors(&mut self, id: PlayerId, target: PlayerId, value: i32) {
        let p = self.state.players.get_mut(id).expect("live player");
        p.tourism.from.resize(
            p.tourism.from.len().max(target.index() + 1),
            Default::default(),
        );
        p.tourism.from[target.index()].visitors = value;
        self.state.touch_player(id);
    }
    pub fn set_influence_points(&mut self, id: PlayerId, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .influence_points = value;
        self.state.touch_player(id);
    }
    pub fn set_units_roster(&mut self, id: PlayerId, value: Vec<c6_core::UnitId>) {
        self.state.players.get_mut(id).expect("live player").units = value;
        self.state.touch_player(id);
    }
    pub fn set_government_legacy_index(&mut self, id: PlayerId, index: usize, value: bool) -> bool {
        let p = self.state.players.get_mut(id).expect("live player");
        let changed = if value {
            p.government_legacies.insert(index)
        } else {
            p.government_legacies.remove(index)
        };
        self.refresh_player_effects(id);
        changed
    }
    pub fn set_revived_player(&mut self, id: PlayerId, target: PlayerId, value: bool) {
        let p = self.state.players.get_mut(id).expect("live player");
        if value {
            p.revived_players.insert(target.index())
        } else {
            p.revived_players.remove(target.index())
        };
        self.state.touch_player(id);
    }
    pub fn set_barbarians_killed(&mut self, id: PlayerId, value: u16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .barbarians_killed = value;
        self.state.touch_player(id);
    }
    pub fn set_gp_fractions(&mut self, id: PlayerId, value: crate::state::great_people::Fractions) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .gp_fractions = value;
        self.state.touch_player(id);
    }
    pub fn set_arsenal_weapon(&mut self, id: PlayerId, index: usize, value: u16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .arsenal
            .weapons[index] = value;
        self.state.touch_player(id);
    }
    pub fn change_repeated_techs(&mut self, id: PlayerId, value: u32) {
        let p = self.state.players.get_mut(id).expect("live player");
        p.repeated_techs = p.repeated_techs.saturating_add(value);
        self.state.touch_player(id);
    }
    pub fn change_repeated_civics(&mut self, id: PlayerId, value: u32) {
        let p = self.state.players.get_mut(id).expect("live player");
        p.repeated_civics = p.repeated_civics.saturating_add(value);
        self.state.touch_player(id);
    }
    pub fn change_cumulative_tourism(&mut self, id: PlayerId, target: PlayerId, value: i64) {
        let p = self.state.players.get_mut(id).expect("live player");
        p.cumulative_tourism
            .resize(p.cumulative_tourism.len().max(target.index() + 1), 0);
        p.cumulative_tourism[target.index()] =
            p.cumulative_tourism[target.index()].saturating_add(value);
        self.state.touch_player(id);
    }

    pub fn set_revived_player_index(&mut self, id: PlayerId, index: usize, value: bool) {
        let p = self.state.players.get_mut(id).expect("live player");
        if value {
            p.revived_players.insert(index)
        } else {
            p.revived_players.remove(index)
        };
        self.state.touch_player(id);
    }
    pub fn add_power_fuel(&mut self, id: PlayerId, value: (ResourceKind, i32)) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .power_fuel
            .push(value);
        self.state.touch_player(id);
    }
    pub fn extend_free_luxuries(
        &mut self,
        id: PlayerId,
        value: impl IntoIterator<Item = (ResourceKind, u8)>,
    ) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .free_luxuries
            .extend(value);
        self.refresh_player_effects(id);
    }
    pub fn record_promotion(&mut self, id: PlayerId, value: (c6_core::PromotionKind, u32)) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .promotion_history
            .push(value);
        self.state.touch_player(id);
    }
    pub fn resize_tourism_flows(
        &mut self,
        id: PlayerId,
        len: usize,
        value: crate::state::works::TourismFlow,
    ) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .tourism
            .from
            .resize(len, value);
        self.state.touch_player(id);
    }

    pub fn clear_strategic_stock(&mut self, id: PlayerId) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .strategic_stock
            .fill(0);
        self.state.touch_player(id);
    }
    pub fn fill_strategic_stock(&mut self, id: PlayerId, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .strategic_stock
            .fill(value);
        self.state.touch_player(id);
    }
}
