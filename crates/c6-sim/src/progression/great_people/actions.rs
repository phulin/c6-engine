//! Great Person action validation, execution and effects on nearby units.
use super::{GameState, PlayerId, Unit, UnitId, WorldMut};
use crate::state::ProductionItem;
use crate::{economy, progression};
use c6_core::{BuildingKind, ResourceKind, TechKind, UnitKind};
use c6_core::{CityId, DistrictId};
use c6_rules::{
    DistrictRole, Feature, Terrain, WorkKind,
    great_people::actions::{Action, Building, Effect, Luxury, Site, Surrounding, Technology},
};

pub enum Activation {
    CreateWork(crate::state::works::Work),
    SpendCharge {
        unit: UnitId,
        action: Action,
        district: Option<DistrictId>,
        city: Option<CityId>,
        count: i32,
        target: Option<UnitId>,
    },
}

pub fn prepare(
    state: &crate::state::GameState,
    actor: PlayerId,
    unit: UnitId,
) -> Option<Activation> {
    let r = state.rules();

    let u = state.units().get(unit)?;
    // ActivateGreatPerson uses the action counter to select its branch.
    // Creators (including Sun Tzu) have zero charges even before publication.
    if u.charges == 0 {
        return progression::works::creation(state, actor, unit).map(Activation::CreateWork);
    }
    if u.owner != actor || u.movement.is_zero() {
        return None;
    }
    let person = state.great_people().individual(unit)?.definition()?;
    if r.great_people_units[person.class as usize] != Some(u.kind) {
        return None;
    }
    let action = person.action()?;
    let b = state.board();
    let plot = u.plot;
    if !b.is_passable_land(plot) && !b.is_navigable_water(plot) {
        return None;
    }
    let def = r.unit(u.kind);
    if crate::movement::orders::crowded(state, u) {
        return None;
    }
    let mut district = None;
    let mut host = None;
    let mut count = 0;
    let mut target = None;
    let combat = || {
        state
            .units_at(plot)
            .filter_map(|id| state.units().get(id))
            .filter(|u| {
                let d = r.unit(u.kind);
                d.on_primary_layer() && d.is_combat()
            })
    };
    let military = || combat().filter(|u| r.unit(u.kind).domain == def.domain);
    match action.site {
        Site::Any => (),
        Site::Owned | Site::Minor | Site::PeacefulMinor | Site::Suzerainty | Site::Enemy => {
            let owner = b.owner(plot)?;
            let minor = state.players().get(owner)?.kind == crate::state::PlayerKind::CityState;
            let war = state.is_at_war(actor, owner);
            let valid = match action.site {
                Site::Owned => owner == actor,
                Site::Minor => minor,
                Site::PeacefulMinor => minor && !war && owner != actor,
                Site::Suzerainty => minor && state.suzerain(owner) == Some(actor),
                Site::Enemy => war,
                _ => unreachable!(),
            };
            if !valid {
                return None;
            }
            host = b.city_owner(plot);
        }
        Site::Vacant => {
            if military().next().is_some() {
                return None;
            }
        }
        Site::NearbyTag(_) | Site::NearbyEnemy | Site::NearbyLand => {
            if !super::military::nearby(state, plot).any(|u| {
                let d = r.unit(u.kind);
                match action.site {
                    Site::NearbyTag(tags) => u.owner == actor && d.flags.ability_tags.matches(tags),
                    Site::NearbyLand => {
                        u.owner == actor && d.is_combat() && d.domain == c6_rules::Domain::Land
                    }
                    Site::NearbyEnemy => state.is_at_war(actor, u.owner) && d.on_primary_layer(),
                    _ => unreachable!(),
                }
            }) {
                return None;
            }
        }
        Site::Military | Site::Single | Site::Experience => {
            // CanActivate checks the required domain (including experience)
            // separately from the standard formation. An embarked land unit
            // can satisfy the latter alongside an existing fleet.
            if !military().any(|u| {
                u.owner == actor
                    && (action.site != Site::Experience || progression::experience::eligible(r, u))
            }) {
                return None;
            }
            if action.site == Site::Single
                && !combat().any(|u| {
                    u.owner == actor
                        && u.formation == c6_rules::MilitaryFormation::Single
                        && r.unit(u.kind).can_form_military_formation()
                })
            {
                return None;
            }
            // GameEventHandler attaches to the first combat unit in the
            // domain, without repeating the activation requirements.
            target = Some(military().next()?.id);
        }
        Site::Barbarians => {
            if !super::military::barbarians(state, plot).any(|u| u.plot != plot) {
                return None;
            }
        }
        Site::RelicSlot => {
            progression::works::relic_slot(state, actor, plot)?;
        }
        Site::Wonder => {
            let site = economy::wonder_construction::contributor_site(state, actor, plot)?;
            host = Some(site.city);
        }
        Site::Frontier => {
            if b.owner(plot).is_some()
                || !b
                    .geometry()
                    .in_radius(plot, 1)
                    .any(|(p, _)| b.owner(p) == Some(actor))
            {
                return None;
            }
        }
        Site::VisibleLuxury => {
            let resource = r.resource(b.resource(plot)?);
            if (def.domain == c6_rules::Domain::Sea && !b.is_navigable_water(plot))
                || (b.district(plot).is_some() && b.owner(plot) != Some(actor))
                || resource.class != c6_rules::ResourceClass::Luxury
                || !state.sees_resource(state.players().get(actor)?, resource)
            {
                return None;
            }
        }
        Site::Near(kind) => {
            count = b
                .geometry()
                .in_radius(plot, 1)
                .filter(|&(p, _)| match kind {
                    Surrounding::Mountain => b.terrain(p) == Terrain::Mountain,
                    Surrounding::Rainforest => b.feature(p) == Feature::Rainforest,
                    Surrounding::NaturalWonder => b.natural_wonder(p).is_some(),
                })
                .count() as i32;
            if count == 0 {
                return None;
            }
        }
        site => {
            let id = b.district(plot)?;
            let d = state.districts().get(id)?;
            let city = state.cities().get(d.city)?;
            let valid_owner = if site == Site::ForeignCampus {
                city.owner != actor && !state.is_at_war(actor, city.owner)
            } else {
                city.owner == actor
            };
            if !valid_owner || b.owner(plot) != Some(city.owner) || !d.completed || d.pillaged {
                return None;
            }
            let required = match site {
                Site::District(role) => role,
                Site::ForeignCampus => DistrictRole::Campus,
                Site::NoCastle => {
                    if city.has_building(BuildingKind::MedievalWalls) {
                        return None;
                    }
                    DistrictRole::Center
                }
                Site::Entertainment => {
                    if r.district(d.kind).replaces.unwrap_or(d.kind)
                        != c6_core::DistrictKind::EntertainmentComplex
                    {
                        return None;
                    }
                    r.district(d.kind).role
                }
                Site::SpaceProject => {
                    if !matches!(city.queue.first()?.item,ProductionItem::Project(k) if r.project(k).space.is_some())
                    {
                        return None;
                    }
                    DistrictRole::Spaceport
                }
                Site::Artifacts => {
                    count = city
                        .works
                        .iter()
                        .filter(|w| w.kind == WorkKind::Artifact)
                        .count() as i32;
                    if count == 0 {
                        return None;
                    }
                    DistrictRole::TheaterSquare
                }
                _ => unreachable!(),
            };
            if r.district(d.kind).role != required
                || (r.district(d.kind).replaces.is_some()
                    && !state
                        .players()
                        .get(actor)?
                        .unique_districts
                        .contains(d.kind.index()))
            {
                return None;
            }
            district = Some(id);
            host = Some(d.city);
        }
    }
    Some(Activation::SpendCharge {
        unit,
        action,
        district,
        city: host,
        target,
        count,
    })
}

pub(crate) fn healing(s: &GameState, unit: &Unit) -> i16 {
    s.great_people()
        .past
        .iter()
        .filter_map(|p| {
            let (owner, id) = p.recipient?;
            if owner != unit.owner {
                return None;
            }
            let bonus = p.person.definition()?.adjacent_healing();
            if bonus == 0 {
                return None;
            }
            let source = s.units().get(id)?;
            (source.owner == unit.owner
                && s.board().geometry().distance(source.plot, unit.plot) <= 1)
                .then_some(bonus)
        })
        .sum()
}

impl Activation {
    pub(crate) fn apply(self, w: &mut WorldMut<'_>, actor: PlayerId) {
        match self {
            Self::CreateWork(work) => progression::works::create(w, work),
            Self::SpendCharge {
                unit,
                action,
                district,
                city: host,
                count,
                target,
            } => {
                let r = w.rules();
                use Effect::*;
                // An engineer who finishes a wonder with the last activation
                // is already expended before the wonder's modifiers take effect.
                let expended = w.state().units().get(unit).unwrap().charges == 1;
                w.spend_unit_charge(unit);
                // ScaleByGameSpeed applies to each modifier argument before effect-specific counts.
                let speed = w.state().game_speed();
                for &effect in action.effects {
                    let p = w.state().players().get(actor).unwrap();
                    let plot = w.state().units().get(unit).unwrap().plot;
                    let city = || host.unwrap();
                    let replacement = |base| {
                        p.unique_buildings
                            .iter_ones()
                            .find_map(|i| {
                                (r.buildings[i].replaces == Some(base))
                                    .then_some(r.buildings[i].kind)
                            })
                            .unwrap_or(base)
                    };
                    match effect {
                        Eurekas(..) | AllEurekas(_) => {
                            let (lo, hi, n) = match effect {
                                Eurekas(lo, hi, n) => (lo, hi, Some(n)),
                                AllEurekas(era) => (era, era, None),
                                _ => unreachable!(),
                            };
                            progression::boosts::eurekas(w, actor, lo, hi, n);
                        }
                        Inspirations(lo, hi, n) => {
                            progression::boosts::inspirations(w, actor, lo, hi, Some(n));
                        }
                        Eureka(tech) | BoostOrGrant(tech) => {
                            let k = match tech {
                                Technology::Chemistry => TechKind::Chemistry,
                                Technology::Printing => TechKind::Printing,
                                Technology::Rocketry => TechKind::Rocketry,
                                Technology::Mathematics => TechKind::Mathematics,
                                Technology::Computers => TechKind::Computers,
                                Technology::Engineering => TechKind::Engineering,
                                Technology::CelestialNavigation => TechKind::CelestialNavigation,
                            };
                            if matches!(effect, BoostOrGrant(_))
                                && p.tech_boosts.contains(k.index())
                            {
                                progression::grant_technology(w, actor, k);
                            } else {
                                progression::boost_tech(w, actor, k);
                            }
                        }
                        CampusWelfare => {
                            let cities = p.cities.clone();
                            for id in cities {
                                w.set_city_engineer_happiness_yields(id, true);
                            }
                        }
                        CultureScience(n) => {
                            let amount = speed.adjust(n) * 100;
                            progression::instant_culture(w, actor, amount);
                            progression::instant_science(w, actor, amount);
                        }
                        FreeEnvoysHere(n) => {
                            let host = w.state().board().owner(plot).unwrap();
                            for _ in 0..n {
                                crate::diplomacy::give_free_envoy(w, actor, host);
                            }
                        }
                        TakeSuzerainty => {
                            let minor = w.state().board().owner(plot).unwrap();
                            crate::diplomacy::influence::take_suzerainty(w, actor, minor);
                        }
                        AbsorbMinor(amount) => {
                            if let Some(id) = host {
                                // A direct gift keeps current loyalty. Only a deal item
                                // performs the extra expulsion sweep over all plots.
                                let loyalty = w.state().cities().get(id).unwrap().loyalty_q8();
                                crate::lifecycle::ownership::transfer(w, id, actor, 100);
                                w.set_city_owner_before_occupation(id, Some(actor));
                                w.set_city_loyalty_q8(id, loyalty);
                                w.adjust_city_military_loyalty(id, amount);
                            }
                        }
                        AdjacencyTourism => {
                            if let Some(c) = host.and_then(|id| w.state().cities().get(id)) {
                                let districts: Vec<_> = c
                                    .districts
                                    .iter()
                                    .copied()
                                    .filter(|&id| {
                                        w.state().districts().get(id).is_some_and(|d| d.completed)
                                    })
                                    .collect();
                                w.add_adjacency_tourism(districts);
                            }
                        }
                        NavalMeleeMovement(n) => super::military::grant_ship(w, actor, plot, n),
                        ReinforceDistricts => {
                            if let Some(id) = host {
                                super::military::reinforce_districts(
                                    w,
                                    actor,
                                    id,
                                    UnitKind::Musketman,
                                );
                            }
                        }
                        Grant(building) => {
                            let base = match building {
                                Building::Library => BuildingKind::Library,
                                Building::University => BuildingKind::University,
                                Building::Market => BuildingKind::Market,
                                Building::Bank => BuildingKind::Bank,
                                Building::AncientWalls => BuildingKind::AncientWalls,
                                Building::MedievalWalls => BuildingKind::MedievalWalls,
                                Building::Shipyard => BuildingKind::Shipyard,
                                Building::Lighthouse => BuildingKind::Lighthouse,
                                Building::Workshop => BuildingKind::Workshop,
                                Building::Factory => BuildingKind::Factory,
                            };
                            let k = replacement(base);
                            economy::construction::grant_building(w, city(), k);
                        }
                        ExtraDistrict => w.grant_extra_district(city()),
                        HousingAmenities(h, a) => w.grant_engineer_housing(city(), h, a),
                        Appeal(a) => w.adjust_city_engineer_appeal(city(), a),
                        RegionalProduction | RegionalEntertainment => {
                            if matches!(effect, RegionalProduction) {
                                w.add_district_regional_effect(district.unwrap(), 3, 2, 0)
                            } else {
                                w.add_district_regional_effect(district.unwrap(), 3, 0, 1)
                            }
                        }
                        Annex => {
                            let s = w.state();
                            // GrantPlot uses Cities::FindClosest. Equal distances keep the first local slot.
                            let closest = p.cities_in_slot_order().min_by_key(|&id| {
                                s.board()
                                    .geometry()
                                    .distance(plot, s.cities().get(id).unwrap().plot)
                            });
                            if let Some(id) = closest {
                                crate::economy::borders::annex(w, id, plot);
                            }
                        }
                        Gold(n) => w.change_gold(actor, i64::from(speed.adjust(n)) * 100),
                        GovernorTitle => {
                            w.set_governor_titles(actor, p.governor_titles.saturating_add(1));
                        }
                        Envoys(n) => {
                            w.set_envoys_available(actor, p.envoys_available.saturating_add(n));
                        }
                        TradeCapacity => {
                            w.add_trade_capacity(actor, 1);
                        }
                        IncomingGold => w.add_city_trading_bonus(city(), 1),
                        Trader => {
                            economy::construction::grant_in_city(w, city(), UnitKind::Trader);
                        }
                        BankSlots => {
                            let bank = replacement(BuildingKind::Bank);
                            w.grant_bank_slots(city(), bank);
                        }
                        GrantLuxury(..) | CopyResource => {
                            let (k, n) = match effect {
                                GrantLuxury(k, n) => (
                                    match k {
                                        Luxury::Perfume => ResourceKind::Perfume,
                                        Luxury::Cosmetics => ResourceKind::Cosmetics,
                                        Luxury::Jeans => ResourceKind::Jeans,
                                        Luxury::Toys => ResourceKind::Toys,
                                    },
                                    n,
                                ),
                                CopyResource => (w.state().board().resource(plot).unwrap(), 1),
                                _ => unreachable!(),
                            };
                            w.add_free_luxury(actor, k, n);
                            economy::allocate_luxuries(w, actor);
                        }
                        Retire(legacy) => {
                            use c6_rules::great_people::actions::Legacy::*;
                            // Each Mausoleum activation attaches a permanent modifier.
                            // Boolean grants (e.g. the culture bomb) remain idempotent.
                            let bonus = if p.gp_bonuses.contains(legacy as usize) {
                                match legacy {
                                    WorkshopCulture => AdditionalWorkshopCulture,
                                    FactoryProduction => AdditionalFactoryProduction,
                                    RocketEngineering => AdditionalRocketEngineering,
                                    SpaceEngineering => AdditionalSpaceEngineering,
                                    _ => legacy,
                                }
                            } else {
                                legacy
                            };
                            w.retire_person(actor, bonus, w.state().board().district(plot));
                        }
                        Technologies(n) => progression::grant_random_technologies(w, actor, n),
                        Relic => progression::works::relic(
                            w,
                            actor,
                            unit,
                            crate::state::works::RelicSource::Unspecified,
                        ),
                        AirSlot => w.grant_extra_air_slot(district),
                        Loyalty(n) => w.adjust_city_military_loyalty(city(), n),
                        Convert => super::military::convert(w, actor, plot),
                        Form(rank) => {
                            let unit = target.unwrap();
                            crate::combat::formations::set_rank(w, unit, rank);
                        }
                        TrainNearby(_) | DamageEnemies | ResetNearby | HealLlaneros => {
                            super::military::area_effect(w, actor, plot, effect);
                        }
                        UnitGold => {
                            let cost = r.unit(w.unit(target.unwrap()).kind).cost;
                            w.change_gold(actor, i64::from(speed.adjust(cost * 4) / 2) * 100);
                        }
                        NearestTrader => {
                            if let Some(id) = p.cities_in_slot_order().min_by_key(|&id| {
                                w.board()
                                    .geometry()
                                    .distance(plot, w.cities().get(id).unwrap().plot)
                            }) {
                                economy::construction::grant_in_city(w, id, UnitKind::Trader);
                            }
                        }
                        BestLandUnit => {
                            if let Some(kind) =
                                economy::construction::best_unit(w.state(), actor, |u| {
                                    u.domain == c6_rules::Domain::Land
                                })
                            {
                                let id = crate::world::spawn_unit(w, actor, kind, plot, None);
                                progression::unit_created(w, id);
                                crate::combat::history::trained(w, id);
                                economy::construction::record_training(w, actor, kind);
                                // Sucre's granted unit starts with FinishMoves before
                                // placement. Its free promotion does not restore them.
                                crate::movement::finish_unit_moves(w, id);
                                progression::experience::promote(w, id);
                                w.set_unit_ignore_resource_maintenance(id, true);
                            }
                        }
                        Promote => progression::experience::promote(w, target.unwrap()),
                        TrainingAbility(ability) => {
                            let id = target.unwrap();
                            if ability.accepts(r.unit(w.state().units().get(id).unwrap().kind)) {
                                w.add_unit_training(id, ability);
                            }
                        }
                        Spawn(kind, promote) => {
                            super::military::reinforce(w, actor, plot, kind, promote)
                        }
                        Faith(n) => w.change_faith(actor, i64::from(speed.adjust(n)) * 100),
                        AdjacencyScience => w.grant_holy_science(district.unwrap()),
                        RevealOil => {
                            if w.reveal_resource(actor, ResourceKind::Oil) {
                                crate::visibility::reveal_resource(
                                    w,
                                    actor,
                                    r.resource(ResourceKind::Oil),
                                );
                            }
                        }
                        SurroundingScience(n) | ArtifactScience(n) => {
                            let n = speed.adjust(n);
                            let (amount, reps) = if matches!(effect, ArtifactScience(_)) {
                                (n * count, 1)
                            } else {
                                (n, count)
                            };
                            for _ in 0..reps {
                                progression::instant_science(w, actor, amount * 100);
                            }
                        }
                        Production(_) | PurchaseProduction | WonderProduction(..) => {
                            let city = city();
                            let amount = match effect {
                                Production(n) => speed.adjust(n),
                                WonderProduction(early, late) => {
                                    let kind = w.state().board().wonder_site(plot).unwrap().kind;
                                    speed.adjust(
                                        if r.wonder(kind).era <= c6_rules::Era::Classical {
                                            early
                                        } else {
                                            late
                                        },
                                    )
                                }
                                PurchaseProduction => {
                                    let order = w
                                        .state()
                                        .cities()
                                        .get(city)
                                        .unwrap()
                                        .active_order()
                                        .unwrap();
                                    let remaining = order.cost / 100 - order.progress / 100;
                                    i64::from(remaining).min(p.gold / 200) as i32
                                }
                                _ => unreachable!(),
                            };
                            economy::grant_production(w, city, amount);
                            if effect == PurchaseProduction {
                                w.change_gold(actor, -200 * i64::from(amount));
                            }
                        }
                    }
                }
                super::activated(w, unit);
                super::finish_activation(w, unit, expended);
            }
        }
    }
}
