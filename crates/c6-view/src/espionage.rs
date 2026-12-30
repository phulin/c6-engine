//! Private orders for the active player's spies.
use crate::PlayerView;
use c6_core::{CityId, DistrictId, DistrictKind, PlayerId, PromotionKind};
use c6_sim::espionage::{self, MissionBriefing, TravelTime};
use c6_sim::state::{City, PlayerKind, intelligence::CitizenId};

/// A row of the travel chooser. The icons do not expose district
/// identifiers, tile positions, damage, or works in a foreign city.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpyDestination<'a> {
    pub owner: PlayerId,
    pub name: &'a str,
    pub capital: bool,
    pub time: TravelTime,
    pub districts: Vec<DistrictKind>,
}
use c6_sim::state::{Phase, espionage::Mission};
use c6_sim::{Command, espionage::Order};

impl PlayerView<'_> {
    pub(crate) fn district_icons(&self, city: &City) -> Vec<DistrictKind> {
        city.districts
            .iter()
            .filter_map(|&id| {
                let d = self.world.state().districts().get(id)?;
                d.completed.then_some(d.kind)
            })
            .collect()
    }

    pub fn spy_destination(&self, spy: u16, city: CityId) -> Option<SpyDestination<'_>> {
        if !self.can_order_spy(Order::Dispatch { spy, city }) {
            return None;
        }
        let time = espionage::travel_time(self.rules(), self.world.state(), self.actor, spy, city)?;
        let city = self.world.state().cities().get(city)?;
        let owner = self.world.state().players().get(city.owner)?;
        Some(SpyDestination {
            owner: owner.id,
            name: &city.name,
            capital: owner.kind == PlayerKind::Major && owner.capital == city.id,
            time,
            districts: self.district_icons(city),
        })
    }

    pub fn spy_mission_briefing(&self, spy: u16, mission: Mission) -> Option<MissionBriefing> {
        if !self.can_order_spy(Order::Operate { spy, mission }) {
            return None;
        }
        espionage::mission_briefing(self.rules(), self.world.state(), self.actor, spy, mission)
    }

    /// First operative covering one of our districts in unit order.
    pub fn guarding_spy(&self, district: DistrictId) -> Option<u16> {
        espionage::guarding_spy(self.rules(), self.world.state(), self.actor, district)
    }

    /// Only a spy awaiting an escape choice can identify their pursuer.
    pub fn pursuing_spy(&self, spy: u16) -> Option<CitizenId> {
        espionage::pursuing_spy(self.rules(), self.world.state(), self.actor, spy)
    }

    /// Only city identifiers accepted by the travel handler are exposed.
    pub fn spy_destinations(&self, spy: u16) -> impl Iterator<Item = CityId> + '_ {
        self.world
            .state()
            .players()
            .iter()
            .filter(|(_, p)| p.alive)
            .flat_map(|(_, p)| p.cities_in_slot_order())
            .filter_map(move |city| {
                self.can_order_spy(Order::Dispatch { spy, city })
                    .then_some(city)
            })
    }

    /// Offensive choices name only the operation. District IDs are
    /// offered exclusively for assignments in our own cities.
    pub fn spy_missions(&self, spy: u16) -> impl Iterator<Item = Mission> + '_ {
        use Mission::*;
        let guards = self
            .player
            .espionage
            .spies
            .get(usize::from(spy))
            .and_then(|entry| entry.as_ref()?.station)
            .and_then(|at| self.own_city(at.city))
            .into_iter()
            .flat_map(|city| city.districts.iter().copied().map(GuardDistrict));
        [
            Counterspy,
            GainSources,
            ListeningPost,
            SiphonFunds,
            StealTechBoost,
            SabotageProduction,
            DisruptRocketry,
            FomentUnrest,
            NeutralizeGovernor,
            FabricateScandal,
            GreatWorkHeist,
            BreachDam,
            RecruitPartisans,
        ]
        .into_iter()
        .chain(guards)
        .filter(move |&mission| self.can_order_spy(Order::Operate { spy, mission }))
    }

    pub fn spy_promotions(&self, spy: u16) -> impl Iterator<Item = PromotionKind> + '_ {
        self.rules()
            .promotions
            .iter()
            .map(|p| p.kind)
            .filter(move |&promotion| self.can_order_spy(Order::Promote { spy, promotion }))
    }

    pub fn spy_capacity(&self) -> usize {
        c6_sim::espionage::capacity(self.rules(), self.world.state(), self.player)
    }

    pub fn spy_escape_routes(&self, spy: u16) -> impl Iterator<Item = c6_core::DistrictKind> + '_ {
        c6_sim::espionage::escape_routes(self.rules(), self.world.state(), self.actor, spy)
            .filter(move |&route| self.can_order_spy(Order::Escape { spy, route }))
    }

    pub fn can_order_spy(&self, order: Order) -> bool {
        if let Some(sim) = self.simulator {
            return sim.validate(self.actor, &Command::Espionage(order)).is_ok();
        }
        // Detached views have the same turn and decision barriers as prepare.
        self.world.state().phase() != Phase::Finished
            && self.actor == self.world.state().active_player()
            && self.player.alive
            && self.world.state().pending_capture().is_none()
            && self
                .world
                .state()
                .congress()
                .pending(self.actor)
                .next()
                .is_none()
            && c6_sim::espionage::validate(self.rules(), self.world.state(), self.actor, order)
                .is_ok()
    }
}

/// City activity is available without an idle agent. Each completed
/// district has at most one tooltip, even if several missions share it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpyCityActivity<'a> {
    pub city: CityId,
    pub owner: PlayerId,
    pub name: &'a str,
    pub capital: bool,
    pub sources_remaining: u32,
    pub districts: Vec<SpyDistrictActivity>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpyDistrictActivity {
    pub kind: DistrictKind,
    pub assignment: Option<(u16, Mission)>,
}

impl<'a> PlayerView<'a> {
    pub fn spy_notices(&self) -> &'a [c6_sim::state::espionage::SpyNotice] {
        self.player.espionage.notices()
    }

    /// The jailer can identify the imprisoned agent for an exchange.
    /// Promotion choices and other private roster details stay hidden.
    pub fn captured_spies(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = (u16, Option<CitizenId>)> + '_ {
        self.world
            .state()
            .players()
            .get(owner)
            .into_iter()
            .flat_map(move |p| {
                p.captives_held_by(self.actor)
                    .map(|i| (i, p.espionage.spies[usize::from(i)].unwrap().citizen))
            })
    }

    /// RefreshCityActivity lists our cities first, then other majors.
    /// Revealed coordinates suffice even with a stale banner under fog.
    pub fn spy_city_activity(&self) -> impl Iterator<Item = SpyCityActivity<'_>> + '_ {
        std::iter::once(self.player)
            .chain(
                self.world
                    .state()
                    .players()
                    .iter()
                    .filter_map(move |(id, p)| {
                        (id != self.actor && p.kind == PlayerKind::Major).then_some(p)
                    }),
            )
            .flat_map(move |p| {
                p.cities_in_slot_order().filter_map(move |city| {
                    let c = self.world.state().cities().get(city)?;
                    if !self.player.discovered.contains(c.plot.index()) {
                        return None;
                    }
                    let districts = c
                        .districts
                        .iter()
                        .filter_map(|&id| {
                            let d = self.world.state().districts().get(id)?;
                            d.completed.then(|| SpyDistrictActivity {
                                kind: d.kind,
                                assignment: espionage::district_assignment(
                                    self.rules(),
                                    self.world.state(),
                                    self.actor,
                                    id,
                                ),
                            })
                        })
                        .collect();
                    Some(SpyCityActivity {
                        city,
                        owner: p.id,
                        name: &c.name,
                        capital: p.kind == PlayerKind::Major && p.capital == city,
                        sources_remaining: self
                            .player
                            .espionage
                            .sources_until(p.id, city)
                            .saturating_sub(self.world.state().turn()),
                        districts,
                    })
                })
            })
    }
}
