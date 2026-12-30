//! Public climate trends and local effects under the viewer's current sight.
use super::{CityId, PlayerKind, PlayerView, PlotId, ProductionItem};
use c6_core::{BuildingKind, PlayerId, ResourceKind};
use c6_sim::state::climate::{Deforestation, HazardChances, ICE_LOSS_PERCENT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClimateForecast {
    /// Live temperature points can fall after carbon recapture.
    pub points: i32,
    /// Last sea-level event. This never decreases.
    pub phase: u8,
    pub sea_level_cm: u16,
    pub ice_loss_percent: u8,
    pub flooded_tiles: usize,
    pub submerged_tiles: usize,
    pub next_ice_loss_turns: Option<i32>,
    pub next_sea_rise_turns: Option<i32>,
    pub deforestation: Option<Deforestation>,
    pub co2_modifier_percent: i32,
    pub hazards: HazardChances,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuelFootprint {
    pub resource: ResourceKind,
    pub co2: i32,
    pub turn_co2: i32,
    /// Whole resources before the military usage multiplier.
    pub turn_consumption: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contributor {
    /// Unmet civilizations have an anonymous row.
    pub player: Option<PlayerId>,
    pub co2: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloodProtection {
    Building { kind: BuildingKind, production: i32 },
    Protected { kind: BuildingKind },
}

/// Latest world-turn sample for the viewer. Fuel consumption this activation
/// changes live CO2 before it affects competition scores and diplomatic favor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarbonBalance {
    pub live: i32,
    pub sampled: i32,
    pub previous: i32,
    pub captured: i32,
    pub average_change: i32,
    pub worst_change: i32,
    pub favor_change: i32,
    /// Relative footprint points from the latest sample, excluding projects.
    /// Absent outside an active competition or for nonparticipants.
    pub accords_points: Option<i32>,
}

impl PlayerView<'_> {
    pub fn carbon_balance(&self) -> CarbonBalance {
        let c = self.world.state().climate();
        let account = c.account(self.actor);
        CarbonBalance {
            live: self.player_co2(),
            sampled: account.map_or(0, |a| a.current),
            previous: account.map_or(0, |a| a.previous),
            captured: account.map_or(0, |a| a.captured / 1000),
            average_change: c.average_change,
            worst_change: c.worst_change,
            favor_change: c.favor_change(self.actor),
            accords_points: self
                .world
                .state()
                .congress()
                .member(c6_rules::CompetitionKind::ClimateAccords, self.actor)
                .then(|| c.accords_points(self.actor)),
        }
    }

    pub fn city_power(&self, city: CityId) -> Option<c6_sim::economy::power::CityPower> {
        self.own_city(city)?;
        c6_sim::economy::power::CityPower::current(self.rules(), self.world.state(), city)
    }

    /// One dispatch after all current queues, growth and citizen assignment.
    /// Pass a legal regional building, power, recapture, expedition or
    /// laser order to replace the front and finish on the host city's
    /// production step. The forecast separates opening income and travel
    /// from each city's production and the rates after dispatch.
    /// Includes research, taxation, disbands and
    /// policy expiry, observed religious spread, governors and loyalty. Unknown
    /// pressure, border draws or resource reveals preclude a forecast.
    /// See PowerForecast for which other turn components are held fixed.
    pub fn power_forecast(
        &self,
        order: Option<(CityId, c6_sim::state::ProductionItem)>,
    ) -> Option<c6_sim::economy::power::PowerForecast> {
        c6_sim::economy::power::forecast(self.world, self.stock_ids, self.actor, order)
    }

    /// Production and purchase gates after the current queues, growth,
    /// loyalty transfers and power dispatch. Uses the same visibility and
    /// randomness restrictions as power_forecast(None).
    pub fn activation_order_forecast(
        &self,
        city: CityId,
        item: c6_sim::state::ProductionItem,
    ) -> Option<c6_sim::economy::power::OrderForecast> {
        c6_sim::economy::power::forecast_order(self.world, self.stock_ids, self.actor, city, item)
    }

    /// Turn of initial ignition. Unseen plots never expose burning or regrowth.
    pub fn fire_started(&self, plot: PlotId) -> Option<u32> {
        if !self.is_visible(plot) || !self.world.state().board().feature(plot).fire_affected() {
            return None;
        }
        let d = &self.world.state().climate().disasters;
        d.active_fires
            .iter()
            .rev()
            .map(|&i| &d.history[i])
            .find(|e| e.plot == plot)
            .map(|e| e.turn)
    }
    pub fn lowland(&self, plot: PlotId) -> Option<c6_sim::state::climate::Lowland> {
        self.is_discovered(plot)
            .then(|| self.world.state().board().lowland(plot))
            .flatten()
    }
    /// Active storms covering this plot. XP2 reveals a storm as soon as
    /// any plot in its current footprint has been discovered. Restrict the
    /// query to discovered plots, including those now under fog.
    pub fn storms_at(
        &self,
        plot: PlotId,
    ) -> impl Iterator<
        Item = (
            c6_rules::disasters::Source,
            c6_rules::disasters::Severity,
            Option<c6_core::Direction>,
        ),
    > + '_ {
        self.world
            .state()
            .active_storms_at(plot)
            .filter(move |_| self.is_discovered(plot))
            .map(|event| (event.source, event.severity, event.direction))
    }
    pub fn reactor(&self, city: CityId) -> Option<&c6_sim::state::disasters::Reactor> {
        if self.world.state().cities().get(city)?.owner != self.actor {
            return None;
        }
        self.world
            .state()
            .climate()
            .disasters
            .reactors
            .iter()
            .find(|r| r.city == city)
    }
    pub fn drought(&self, plot: PlotId) -> Option<bool> {
        self.is_visible(plot)
            .then(|| self.world.state().climate().disasters.drought_at(plot))
    }
    pub fn fertility(&self, plot: PlotId) -> Option<c6_core::Yields> {
        self.is_visible(plot)
            .then(|| self.world.state().climate().disasters.fertility(plot))
    }
    pub fn volcano_active(&self, plot: PlotId) -> Option<bool> {
        if !self.is_discovered(plot) {
            return None;
        }
        self.world
            .state()
            .volcano_at(plot)
            .map(|v| v.active_since.is_some())
    }
    /// Severity and remaining turns on a visible cone or affected neighbor.
    pub fn eruption_at(&self, plot: PlotId) -> Option<(c6_rules::disasters::Severity, u32)> {
        self.is_visible(plot)
            .then(|| self.world.state().eruption_at(plot))
            .flatten()
    }
    pub fn flooded(&self, plot: PlotId) -> Option<bool> {
        self.is_visible(plot)
            .then(|| self.world.state().board().is_flooded(plot))
    }
    pub fn submerged(&self, plot: PlotId) -> Option<bool> {
        self.is_visible(plot)
            .then(|| self.world.state().board().is_submerged(plot))
    }
    pub fn climate_phase(&self) -> u8 {
        self.world.state().climate().phase
    }

    pub fn temperature_change(&self) -> f32 {
        self.world
            .state()
            .climate()
            .temperature_change(self.rules(), self.world.state().game_speed())
    }

    pub fn world_co2(&self) -> i32 {
        self.world
            .state()
            .climate()
            .total_co2(self.rules(), self.world.state().game_speed())
    }

    pub fn player_co2(&self) -> i32 {
        self.world
            .state()
            .climate()
            .account(self.actor)
            .map_or(0, |a| {
                a.co2(self.rules(), self.world.state().game_speed(), false)
            })
    }
}

impl PlayerView<'_> {
    /// Global climate screen. Estimates are the last positive-rate projections,
    /// hidden after phase VII even if later capture lowers the temperature.
    pub fn climate_forecast(&self) -> ClimateForecast {
        let c = self.world.state().climate();
        let board = self.world.state().board();
        let estimate = |turns: Option<i32>| turns.filter(|&n| n > 0 && c.phase < 7);
        ClimateForecast {
            points: c.level(self.rules(), self.world.state().game_speed()),
            phase: c.phase,
            sea_level_cm: u16::from(c.phase) * 50,
            ice_loss_percent: ICE_LOSS_PERCENT[usize::from(c.phase)],
            flooded_tiles: board.flooded_count(),
            submerged_tiles: board.submerged_count(),
            next_ice_loss_turns: estimate(c.next_ice_loss_turns),
            next_sea_rise_turns: estimate(c.next_sea_rise_turns),
            deforestation: c.deforestation,
            co2_modifier_percent: c.modifier_percent,
            hazards: c.hazard_chances,
        }
    }

    /// Civilization totals include eliminated majors and subtract their capture.
    pub fn climate_contributors(&self) -> impl Iterator<Item = Contributor> + '_ {
        let c = self.world.state().climate();
        self.world
            .state()
            .players()
            .iter()
            .filter(|(_, p)| p.kind == PlayerKind::Major)
            .map(move |(id, _)| Contributor {
                player: (id == self.actor || self.has_met(id)).then_some(id),
                co2: c.account(id).map_or(0, |a| {
                    a.co2(self.rules(), self.world.state().game_speed(), false)
                }),
            })
    }

    pub fn player_fuel_footprints(&self) -> impl Iterator<Item = FuelFootprint> + '_ {
        self.fuel_footprints(false)
    }

    /// The resource tab sums independently rounded values for living majors.
    /// Carbon capture and deforestation are applied outside individual fuel rows.
    pub fn world_fuel_footprints(&self) -> impl Iterator<Item = FuelFootprint> + '_ {
        self.fuel_footprints(true)
    }

    fn fuel_footprints(&self, global: bool) -> impl Iterator<Item = FuelFootprint> + '_ {
        let c = self.world.state().climate();
        let speed = self.world.state().game_speed();
        self.rules()
            .resources
            .iter()
            .filter(|def| def.co2_per_resource > 0)
            .filter_map(move |def| {
                let mut row = FuelFootprint {
                    resource: def.kind,
                    co2: 0,
                    turn_co2: 0,
                    turn_consumption: 0,
                };
                for (id, p) in self.world.state().players().iter() {
                    if (global && (!p.alive || p.kind != PlayerKind::Major))
                        || (!global && id != self.actor)
                    {
                        continue;
                    }
                    if let Some(f) = c
                        .account(id)
                        .and_then(|a| a.fuels.iter().find(|f| f.resource == def.kind))
                    {
                        row.co2 += f.co2(self.rules(), speed, false);
                        row.turn_co2 += f.co2(self.rules(), speed, true);
                        row.turn_consumption += f.turn.raw_q8 / 256;
                    }
                }
                (row.co2 > 0).then_some(row)
            })
    }

    /// Only owned lowlands expose construction progress. The map reports
    /// whole production invested, even while the barrier is suspended.
    pub fn flood_protection(&self, plot: PlotId) -> Option<FloodProtection> {
        let city = self.own_city(self.visible_owning_city(plot)?)?;
        let b = self.world.state().board();
        b.lowland(plot)?;
        if b.is_submerged(plot) {
            return None;
        }
        let mut best = None;
        for def in self
            .rules()
            .buildings
            .iter()
            .filter(|def| def.blocks_coastal_flooding)
        {
            let kind = def.kind;
            if city.has_building(kind) {
                return Some(FloodProtection::Protected { kind });
            }
            if city.building_plot(kind).is_some() {
                let production = city
                    .queue
                    .iter()
                    .chain(&city.suspended)
                    .find(|o| o.item == ProductionItem::Building(kind) && o.has_progress())
                    .map_or(0, |o| o.progress / 100);
                if best.is_none_or(|(_, previous)| production > previous) {
                    best = Some((kind, production));
                }
            }
        }
        best.map(|(kind, production)| FloodProtection::Building { kind, production })
    }
}
