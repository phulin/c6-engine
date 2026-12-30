use super::WorldMut;
use c6_core::PlayerId;

impl WorldMut<'_> {
    pub fn set_tourism_fraction_q8(&mut self, player: PlayerId, source: PlayerId, fraction: u8) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.tourism.from.resize(
                p.tourism.from.len().max(source.index() + 1),
                Default::default(),
            );
            p.tourism.from[source.index()].fraction_q8 = fraction;
            self.state.touch_player(player);
        }
    }

    pub fn set_last_visitors(&mut self, player: PlayerId, visitors: i32) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.tourism.last_visitors = visitors;
            self.state.touch_player(player);
        }
    }

    pub fn set_tourism_band_level(&mut self, player: PlayerId, index: usize, level: i32) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.tourism.bands[index].level = level;
            self.state.touch_player(player);
        }
    }

    pub fn set_campus_tourism_reward(&mut self, player: PlayerId, value: u16) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.competition_rewards.campus_tourism = value;
            self.state.touch_player(player);
        }
    }

    pub fn set_band_sales_reward(&mut self, player: PlayerId, value: u16) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.competition_rewards.band_sales = value;
            self.state.touch_player(player);
        }
    }

    pub fn set_tech_boost(&mut self, player: PlayerId, kind: c6_core::TechKind, enabled: bool) {
        if let Some(p) = self.state.players.get_mut(player) {
            if enabled {
                p.tech_boosts.insert(kind.index());
            } else {
                p.tech_boosts.remove(kind.index());
            }
            self.state.touch_player(player);
        }
    }

    pub fn set_civic_boost(&mut self, player: PlayerId, kind: c6_core::CivicKind, enabled: bool) {
        if let Some(p) = self.state.players.get_mut(player) {
            if enabled {
                p.civic_boosts.insert(kind.index());
            } else {
                p.civic_boosts.remove(kind.index());
            }
            self.state.touch_player(player);
        }
    }
}

impl WorldMut<'_> {
    pub fn unlock_government_legacy(&mut self, player: PlayerId, tier: u8) {
        if let Some(p) = self.state.players.get_mut(player) {
            crate::progression::government::unlock_legacy(self.rules, p, tier);
            self.empire_tables(player);
            let cities = self.state.players.get(player).unwrap().cities.clone();
            self.state.owned_yields(&cities);
            self.state.player_trade(player);
        }
    }
}

impl WorldMut<'_> {
    pub fn record_tourism_location(
        &mut self,
        player: PlayerId,
        location: crate::state::works::TourismLocation,
    ) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.tourism.locations.push(location);
            self.state.touch_player(player);
        }
    }
}
