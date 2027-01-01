use super::WorldMut;
use c6_core::PlayerId;

impl WorldMut<'_> {
    pub fn set_tourism_fraction_q8(&mut self, player: PlayerId, source: PlayerId, fraction: u8) {
        self.update_player_if_present(player, |p| {
            p.tourism.from.resize(
                p.tourism.from.len().max(source.index() + 1),
                Default::default(),
            );
            p.tourism.from[source.index()].fraction_q8 = fraction;
        });
    }

    pub fn set_last_visitors(&mut self, player: PlayerId, visitors: i32) {
        self.update_player_if_present(player, |p| p.tourism.last_visitors = visitors);
    }

    pub fn set_tourism_band_level(&mut self, player: PlayerId, index: usize, level: i32) {
        self.update_player_if_present(player, |p| p.tourism.bands[index].level = level);
    }

    pub fn set_campus_tourism_reward(&mut self, player: PlayerId, value: u16) {
        self.update_player_if_present(player, |p| p.competition_rewards.campus_tourism = value);
    }

    pub fn set_band_sales_reward(&mut self, player: PlayerId, value: u16) {
        self.update_player_if_present(player, |p| p.competition_rewards.band_sales = value);
    }

    pub fn set_tech_boost(&mut self, player: PlayerId, kind: c6_core::TechKind, enabled: bool) {
        self.update_player_if_present(player, |p| {
            if enabled {
                p.tech_boosts.insert(kind.index());
            } else {
                p.tech_boosts.remove(kind.index());
            }
        });
    }

    pub fn set_civic_boost(&mut self, player: PlayerId, kind: c6_core::CivicKind, enabled: bool) {
        self.update_player_if_present(player, |p| {
            if enabled {
                p.civic_boosts.insert(kind.index());
            } else {
                p.civic_boosts.remove(kind.index());
            }
        });
    }

    pub fn unlock_government_legacy(&mut self, player: PlayerId, tier: u8) {
        let rules = self.state.rules();
        self.update_player_if_present(player, |p| {
            crate::progression::government::unlock_legacy(rules, p, tier);
        });
    }

    pub fn record_tourism_location(
        &mut self,
        player: PlayerId,
        location: crate::state::works::TourismLocation,
    ) {
        self.update_player_if_present(player, |p| {
            p.tourism.locations.push(location);
        });
    }
}

#[test]
fn setter_revisions_follow_entity_presence() {
    use c6_core::{CityId, DistrictId};

    let mut sim = crate::Simulator::new_stock(Default::default()).unwrap();
    let mut world = sim.world_mut();
    let player = world.state().active_player();
    let tick = world.state().derived().tick;

    world.set_gold(PlayerId::NONE, 100);
    world.set_district_hp(DistrictId::NONE, 10);
    assert_eq!(world.state().derived().tick, tick);

    world.set_city_hp(CityId::NONE, 10);
    assert_eq!(world.state().derived().tick, tick + 1);

    world.set_gold(player, 100);
    assert_eq!(
        world.state().derived().player_tick[player.index()],
        tick + 2
    );
    world.set_influence_points(player, 10);
    assert_eq!(
        world.state().derived().player_tick[player.index()],
        tick + 3
    );
}

#[test]
#[should_panic(expected = "live player")]
fn setters_requiring_a_live_player_reject_missing_ids() {
    let mut sim = crate::Simulator::new_stock(Default::default()).unwrap();
    sim.world_mut().set_influence_points(PlayerId::NONE, 10);
}
