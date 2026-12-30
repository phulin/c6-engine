//! Player-private diplomatic intelligence. No unfiltered incident queue
//! or foreign observation records are exposed to the observer.
use crate::PlayerView;
use c6_core::{CityId, EntityId, PlayerId, PlotId};
use c6_sim::state::intelligence::{Contact, Report, Visibility};

impl<'a> PlayerView<'a> {
    /// Operations resolved by our own agents, including lost and captive agents.
    pub fn spy_history(&self) -> &'a [c6_sim::state::espionage::MissionRecord] {
        self.player.espionage.missions()
    }

    /// The Ancient draw has VISIBILITY_FULL (Open) in RandomAgendasInEra.
    pub fn opening_agenda(&self, other: PlayerId) -> Option<c6_rules::OpeningAgenda> {
        if other != self.actor && self.diplomatic_visibility(other)? < 2 {
            return None;
        }
        self.world.state().players().get(other)?.opening_agenda
    }

    /// RandomAgendasForCivic assigns Secret access independently of the Ancient draw.
    pub fn civic_agenda(&self, other: PlayerId) -> Option<c6_rules::RandomAgenda> {
        if other != self.actor && self.diplomatic_visibility(other)? < 3 {
            return None;
        }
        self.world.state().players().get(other)?.civic_agenda
    }

    pub fn diplomatic_sources(&self, other: PlayerId) -> Option<Visibility> {
        (self.has_met(other) && self.player.alive && self.world.state().players().get(other)?.alive)
            .then(|| {
                c6_sim::diplomacy::intelligence::sources(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                    other,
                )
            })
    }
    /// Last attribution as of our own deactivation. Live combat uses current sources.
    pub fn gossip_contact(&self, other: PlayerId) -> Option<Contact> {
        self.world.state().intelligence().contact(self.actor, other)
    }
    pub fn gossip_reports(&self) -> &'a [Report] {
        self.world.state().intelligence().reports(self.actor)
    }

    /// Band name at performance time, indexed by position in our own reports.
    pub fn gossip_band_name(&self, report: usize) -> Option<&'a str> {
        self.world
            .state()
            .intelligence()
            .band_name(self.actor, report)
    }

    /// Surveyed city centers in plot order. Amani may be posted under fog.
    /// Keep the last known owner and city ID until the plot is seen again.
    pub fn remembered_city_state_centers(
        &self,
        minor: PlayerId,
    ) -> impl Iterator<Item = (PlotId, CityId)> + '_ {
        let known = self.city_state(minor).is_some();
        self.player.discovered.iter_ones().filter_map(move |i| {
            let plot = self.player.remembered[i];
            (known
                && plot.owner() == Some(minor)
                && plot.district_kind == self.stock_ids.city_center)
                .then_some((PlotId::new(i as u32), plot.district_city?))
        })
    }
}

use c6_core::{BuildingKind, DistrictKind, ProjectKind, ReligionId, UnitKind, WonderKind};
use c6_rules::{GovernorKind, MilitaryFormation};
use c6_sim::economy;
use c6_sim::state::{City, PlayerKind, ProductionItem};

/// XP2 city banners show a posting at Limited, its identity at Open and
/// establishment at Secret. Foreign ambassadors in a city-state share an icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GovernorIntelligence {
    pub owner: PlayerId,
    pub governor: Option<GovernorKind>,
    /// Zero once established. No timer is disclosed below Secret.
    pub turns_remaining: Option<u8>,
}

/// Only the active definition is visible. District references, placement
/// coordinates, repair orders and the rest of the queue stay private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProductionType {
    Unit(UnitKind, MilitaryFormation),
    Building(BuildingKind),
    District(DistrictKind),
    Wonder(WonderKind),
    Project(ProjectKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObservedProduction {
    pub kind: ProductionType,
    pub turns_remaining: Option<i32>,
    /// The clamped banner meter in basis points. This excludes overflow.
    pub progress_basis_points: u16,
}

/// Information available through a foreign city's espionage overview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CityIntelligence {
    pub production: Option<ObservedProduction>,
    pub population: u16,
    pub housing: i32,
    pub amenities: i32,
    pub amenities_needed: i32,
    pub net_amenities: i32,
    pub loyalty: i16,
    pub power_demand: u16,
    pub power_supplied: u16,
    pub districts: Vec<DistrictKind>,
    pub buildings: Vec<BuildingKind>,
    pub wonders: Vec<WonderKind>,
    pub trading_posts: Vec<PlayerId>,
    pub followers: Vec<(ReligionId, u16)>,
}

impl PlayerView<'_> {
    /// A revealed banner is accessible in fog. A discovered tile alone
    /// is insufficient, including a city founded after the last survey.
    fn foreign_banner(&self, id: CityId) -> Option<&City> {
        let city = self.world.state().cities().get(id)?;
        let known = self.remembered_plot(city.plot)?;
        (city.owner != self.actor
            && self.player.alive
            && self.player.kind == PlayerKind::Major
            && self.has_met(city.owner)
            && known.district_kind == self.stock_ids.city_center
            && known.district_city == Some(id)
            && known.owner() == Some(city.owner))
        .then_some(city)
    }

    /// Foreign postings are gated by access to the governor's civilization,
    /// which can differ from the city's owner for an ambassador.
    pub fn foreign_governors(&self, id: CityId) -> impl Iterator<Item = GovernorIntelligence> + '_ {
        let city = self.foreign_banner(id);
        self.world
            .state()
            .players()
            .iter()
            .filter_map(move |(owner, p)| {
                let city = city?;
                let g = p.governor_at(id)?;
                let access = self.diplomatic_visibility(owner)?;
                if owner == self.actor || access == 0 {
                    return None;
                }
                let turns_remaining = (access >= 3).then(|| p.governor_turns_remaining(g, id));
                Some(GovernorIntelligence {
                    owner,
                    governor: (access >= 2 && city.owner == owner).then_some(g),
                    turns_remaining,
                })
            })
    }

    fn observed_production(&self, city: &City) -> Option<ObservedProduction> {
        let order = city.queue.first()?;
        let item = order.item;
        let kind = match item {
            ProductionItem::Building(k) | ProductionItem::RepairBuilding(k) => {
                ProductionType::Building(k)
            }
            ProductionItem::District { kind, .. } => ProductionType::District(kind),
            ProductionItem::RepairDistrict(id) => {
                ProductionType::District(self.world.state().districts().get(id)?.kind)
            }
            ProductionItem::Wonder { kind, .. } => ProductionType::Wonder(kind),
            ProductionItem::Unit(k) | ProductionItem::Formation { kind: k, .. } => {
                ProductionType::Unit(k, item.rank())
            }
            ProductionItem::Project(k) => ProductionType::Project(k),
        };
        // XP2 UpdateProduction uses the single unit price for the final
        // meter even for corps and armies. Turns still use the formation.
        // Restore the progress seeded on pillage, which our repair orders
        // represent as a discount instead.
        let meter = match item {
            ProductionItem::Formation { kind, .. } => ProductionItem::Unit(kind),
            ProductionItem::RepairBuilding(k) => ProductionItem::Building(k),
            ProductionItem::RepairDistrict(id) => {
                let d = self.world.state().districts().get(id)?;
                ProductionItem::District {
                    kind: d.kind,
                    plot: d.plot,
                }
            }
            other => other,
        };
        let price = |item| {
            economy::city_production_cost_hundredths(self.rules(), self.world.state(), city, item)
        };
        let total = match item {
            ProductionItem::Wonder { .. } => economy::production_cost_hundredths(
                self.rules(),
                self.world.state(),
                city.owner,
                item,
            ),
            _ => price(meter),
        };
        let credit = match item {
            ProductionItem::RepairBuilding(_)
            | ProductionItem::RepairDistrict(_)
            | ProductionItem::Wonder { .. } => total - price(item),
            _ => 0,
        };
        let invested =
            (i64::from(order.progress) + i64::from(credit)) * 64 + i64::from(order.fraction);
        let progress_basis_points =
            (invested * 10000 / (i64::from(total.max(1)) * 64)).clamp(0, 10000) as u16;
        Some(ObservedProduction {
            progress_basis_points,
            kind,
            turns_remaining: economy::forecast_turns(
                self.rules(),
                self.world.state(),
                city,
                item,
                0,
            ),
        })
    }

    /// Visibilities_XP2 grants Secret access to the current capital and
    /// Top Secret access to all known cities. This grants no plot sight.
    pub fn city_intelligence(&self, id: CityId) -> Option<CityIntelligence> {
        let c = self.foreign_banner(id)?;
        let owner = self.world.state().players().get(c.owner)?;
        match self.diplomatic_visibility(c.owner)? {
            4 => (),
            3 if owner.capital == id => (),
            _ => return None,
        }
        let net_amenities = economy::city_net_amenities(self.rules(), self.world.state(), id);
        let amenities_needed = economy::amenities_needed(c.population);
        Some(CityIntelligence {
            production: self.observed_production(c),
            population: c.population,
            housing: economy::city_housing(self.rules(), self.world.state(), id),
            amenities: net_amenities + amenities_needed,
            amenities_needed,
            net_amenities,
            loyalty: c.loyalty,
            // The banner reads current requirements and all available
            // supply. Dispatch stored only the part used at that time.
            power_demand: c.required_power(self.rules()),
            power_supplied: (economy::power::free_power(self.rules(), self.world.state(), c)
                + i32::from(c.temporary_power()))
            .clamp(0, i32::from(u16::MAX)) as u16,
            districts: self.district_icons(c),
            buildings: self
                .rules()
                .buildings
                .iter()
                .filter_map(|b| c.buildings.contains(b.kind.index()).then_some(b.kind))
                .collect(),
            wonders: self
                .rules()
                .wonders
                .iter()
                .filter_map(|w| {
                    (self.world.state().wonder_city(w.kind) == Some(id)).then_some(w.kind)
                })
                .collect(),
            trading_posts: c
                .trading_posts
                .iter_ones()
                .map(PlayerId::from_index)
                .filter(|&p| p == self.actor || self.has_met(p))
                .collect(),
            followers: c
                .faiths
                .iter()
                .filter_map(|f| {
                    let count = c.followers(f.religion);
                    (f.religion.is_some() && count > 0).then_some((f.religion, count))
                })
                .collect(),
        })
    }
}

#[test]
fn opening_agenda_requires_contact_and_open_visibility() {
    use c6_rules::{Leader, OpeningAgenda};
    use c6_sim::Simulator;
    use c6_sim::state::diplomacy::{DiplomaticMission, Representation};
    let sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    let [a, b] = [0, 1].map(PlayerId::new);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let observe = |s: &c6_sim::state::GameState, target| {
        let sim = Simulator::from_snapshot(s.clone());
        PlayerView::from_simulator(&sim, a)
            .unwrap()
            .opening_agenda(target)
    };
    let score = |s: &c6_sim::state::GameState| {
        let sim = Simulator::from_snapshot(s.clone());
        PlayerView::from_simulator(&sim, a)
            .unwrap()
            .opinion_of_me(b)
            .unwrap()
    };
    use c6_rules::modifier::opinion::Opinion::*;
    w.edit_age(a, |p| p.age = c6_rules::Age::Heroic);
    assert_eq!(
        w.state().diplomacy().opinion(b, a, SympathizerGolden).value,
        0
    );
    assert_eq!(observe(w.state(), a), Some(OpeningAgenda::StandingArmy));
    assert_eq!(observe(w.state(), b), None);
    w.set_met(a, b);
    w.set_representation(a, b, Representation::Present(DiplomaticMission::Delegation));
    assert_eq!(observe(w.state(), b), None);
    assert!(
        score(w.state())
            .iter()
            .any(|m| m.reason.is_none() && m.value == -6)
    );
    w.player_mut(a)
        .unwrap()
        .insert_tech(sim.stock_ids().printing);
    assert_eq!(observe(w.state(), b), Some(OpeningAgenda::Sympathizer));
    assert!(
        score(w.state())
            .iter()
            .any(|m| m.reason == Some(SympathizerGolden) && m.value == -6)
    );
    w.edit_age(a, |p| p.age = c6_rules::Age::Dark);
    assert!(
        score(w.state())
            .iter()
            .any(|m| m.reason == Some(SympathizerDark) && m.value == 6)
    );
    w.edit_age(a, |p| p.age = c6_rules::Age::Normal);
    assert!(score(w.state()).iter().all(|m| m.value.abs() != 6));
    w.set_representation(a, b, Representation::None);
    assert_eq!(observe(w.state(), b), None);
}

#[test]
fn civic_agenda_and_its_opinion_need_secret_access() {
    use c6_rules::{Leader, RandomAgenda::*, modifier::opinion::Opinion::*};
    use c6_sim::Simulator;
    use c6_sim::state::diplomacy::{Deal, DiplomaticMission, Representation, Terms};
    let sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    let [a, b] = [0, 1].map(PlayerId::new);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(b).unwrap().set_opening_agenda(Some(Devout));
    w.player_mut(b).unwrap().set_civic_agenda(Some(Sympathizer));
    w.set_met(a, b);
    w.edit_age(a, |p| p.age = c6_rules::Age::Heroic);
    w.set_representation(a, b, Representation::Present(DiplomaticMission::Delegation));
    w.player_mut(a)
        .unwrap()
        .insert_tech(sim.stock_ids().printing);
    let observe = |s: &c6_sim::state::GameState| {
        let sim = Simulator::from_snapshot(s.clone());
        let v = PlayerView::from_simulator(&sim, a).unwrap();
        let reason = v
            .opinion_of_me(b)
            .unwrap()
            .iter()
            .find(|m| m.value == -6)
            .unwrap()
            .reason;
        (v.opening_agenda(b), v.civic_agenda(b), reason)
    };
    assert_eq!(observe(w.state()), (Some(Devout), None, None));
    w.add_deal(Deal {
        from: a,
        to: b,
        terms: Terms {
            alliance: Some(c6_rules::Alliance::Research),
            ..Default::default()
        },
        active: true,
        expires: 30,
    });
    assert_eq!(
        observe(w.state()),
        (Some(Devout), Some(Sympathizer), Some(SympathizerGolden))
    );
    w.set_representation(a, b, Representation::None);
    assert_eq!(observe(w.state()), (Some(Devout), None, None));
}
