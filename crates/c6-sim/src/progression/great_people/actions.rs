//! Great Person action validation, execution and effects on nearby units.
use super::{CompiledRules, GameState, PlayerId, StockIds, Unit, UnitId, WorldMut};
use crate::{GameEvent, SimRuntime, economy, progression};
use c6_core::{CityId, DistrictId};
use c6_rules::{
    DistrictRole, Feature, Terrain, WorkKind,
    great_people::actions::{Action, Building, Effect, Luxury, Site, Surrounding, Technology},
};
use c6_state::ProductionItem;

pub struct Activation(Plan);

enum Plan {
    Publish(c6_state::works::Work),
    SpendCharge(ChargedAction),
}

struct ChargedAction {
    unit: UnitId,
    action: Action,
    district: Option<DistrictId>,
    city: Option<CityId>,
    count: i32,
    target: Option<UnitId>,
}

pub fn prepare(
    ids: StockIds,
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    unit: UnitId,
) -> Option<Activation> {
    let u = s.units().get(unit)?;
    // ActivateGreatPerson uses the action counter to select its branch.
    // Creators (including Sun Tzu) have zero charges even before publication.
    if u.charges == 0 {
        return progression::works::creation(r, s, actor, unit)
            .map(|work| Activation(Plan::Publish(work)));
    }
    if u.owner != actor || u.movement.is_zero() {
        return None;
    }
    let person = s.great_people().individual(unit)?.definition()?;
    if r.great_people_units[person.class as usize] != Some(u.kind) {
        return None;
    }
    let action = person.action()?;
    let b = s.board();
    let plot = u.plot;
    if !b.is_passable_land(plot) && !b.is_navigable_water(plot) {
        return None;
    }
    let def = r.unit(u.kind);
    if crate::movement::orders::crowded(r, s, rt, u) {
        return None;
    }
    let mut district = None;
    let mut host = None;
    let mut count = 0;
    let mut target = None;
    let combat = || {
        rt.units_at(plot)
            .filter_map(|id| s.units().get(id))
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
            let minor = s.players().get(owner)?.kind == c6_state::PlayerKind::CityState;
            let war = s.is_at_war(actor, owner);
            let valid = match action.site {
                Site::Owned => owner == actor,
                Site::Minor => minor,
                Site::PeacefulMinor => minor && !war && owner != actor,
                Site::Suzerainty => minor && s.suzerain(owner) == Some(actor),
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
        Site::Single | Site::Experience => {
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
            if !super::military::barbarians(r, s, rt, plot).any(|u| u.plot != plot) {
                return None;
            }
        }
        Site::RelicSlot => {
            progression::works::relic_slot(r, s, actor, plot)?;
        }
        Site::Wonder => {
            let site = economy::wonder_construction::contributor_site(s, actor, plot)?;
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
                || !s.sees_resource(s.players().get(actor)?, resource)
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
            let d = s.districts().get(id)?;
            let city = s.cities().get(d.city)?;
            let valid_owner = if site == Site::ForeignCampus {
                city.owner != actor && !s.is_at_war(actor, city.owner)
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
                    if city.has_building(ids.medieval_walls) {
                        return None;
                    }
                    DistrictRole::Center
                }
                Site::Entertainment => {
                    if r.district(d.kind).replaces.unwrap_or(d.kind) != ids.entertainment_complex {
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
                    && !s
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
    Some(Activation(Plan::SpendCharge(ChargedAction {
        unit,
        action,
        district,
        city: host,
        target,
        count,
    })))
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
    pub(crate) fn apply(
        self,
        r: &CompiledRules,
        ids: StockIds,
        w: &mut WorldMut<'_>,
        rt: &SimRuntime,
        actor: PlayerId,
        events: &mut Vec<GameEvent>,
    ) {
        match self.0 {
            Plan::Publish(work) => progression::works::publish(r, w, work, events),
            Plan::SpendCharge(plan) => plan.apply(r, ids, w, rt, actor, events),
        }
    }
}

impl ChargedAction {
    pub(crate) fn apply(
        self,
        r: &CompiledRules,
        ids: StockIds,
        w: &mut WorldMut<'_>,
        rt: &SimRuntime,
        actor: PlayerId,
        events: &mut Vec<GameEvent>,
    ) {
        use Effect::*;
        // An engineer who finishes a wonder with the last activation
        // is already expended before the wonder's modifiers take effect.
        let expended = w.state().units().get(self.unit).unwrap().charges == 1;
        w.edit_unit(self.unit, |u| u.charges -= 1);
        // ScaleByGameSpeed applies to each modifier argument before effect-specific counts.
        let speed = w.state().game_speed();
        for &effect in self.action.effects {
            let p = w.state().players().get(actor).unwrap();
            let plot = w.state().units().get(self.unit).unwrap().plot;
            let city = || self.city.unwrap();
            let replacement = |base| {
                p.unique_buildings
                    .iter_ones()
                    .find_map(|i| {
                        (r.buildings[i].replaces == Some(base)).then_some(r.buildings[i].kind)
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
                    progression::boosts::eurekas(r, w, actor, lo, hi, n);
                }
                Inspirations(lo, hi, n) => {
                    progression::boosts::inspirations(r, w, actor, lo, hi, Some(n));
                }
                Eureka(tech) | BoostOrGrant(tech) => {
                    let k = match tech {
                        Technology::Chemistry => ids.chemistry,
                        Technology::Printing => ids.printing,
                        Technology::Rocketry => ids.rocketry,
                        Technology::Mathematics => ids.mathematics,
                        Technology::Computers => ids.computers,
                        Technology::Engineering => ids.engineering,
                        Technology::CelestialNavigation => ids.celestial_navigation,
                    };
                    if matches!(effect, BoostOrGrant(_)) && p.tech_boosts.contains(k.index()) {
                        progression::grant_technology(r, w, actor, k);
                    } else {
                        progression::boost_tech(r, w, actor, k);
                    }
                }
                CampusWelfare => {
                    let cities = p.cities.clone();
                    for id in cities {
                        w.edit_city(id, |c| c.engineers.happiness_yields = true);
                    }
                }
                ScienceCulture(n) => {
                    let amount = speed.adjust(n) * 100;
                    progression::instant_science(r, w, actor, amount);
                    progression::instant_culture(r, w, actor, amount);
                }
                FreeEnvoysHere(n) => {
                    let host = w.state().board().owner(plot).unwrap();
                    for _ in 0..n {
                        crate::diplomacy::give_free_envoy(r, w, actor, host);
                    }
                }
                TakeSuzerainty => {
                    let minor = w.state().board().owner(plot).unwrap();
                    crate::diplomacy::influence::take_suzerainty(r, w, actor, minor, events);
                }
                AbsorbMinor(amount) => {
                    if let Some(id) = self.city {
                        // A direct gift keeps current loyalty. Only a deal item
                        // performs the extra expulsion sweep over all plots.
                        let loyalty = w.state().cities().get(id).unwrap().loyalty_q8();
                        crate::lifecycle::ownership::transfer(r, w, id, actor, 100);
                        w.edit_city(id, |c| {
                            c.owner_before_occupation = Some(actor);
                            c.set_loyalty_q8(loyalty);
                            c.military_loyalty += amount;
                        });
                    }
                }
                AdjacencyTourism => {
                    if let Some(c) = self.city.and_then(|id| w.state().cities().get(id)) {
                        let districts: Vec<_> = c
                            .districts
                            .iter()
                            .copied()
                            .filter(|&id| {
                                w.state().districts().get(id).is_some_and(|d| d.completed)
                            })
                            .collect();
                        w.edit_great_people(|gp| gp.adjacency_tourism.extend(districts));
                    }
                }
                NavalMeleeMovement(n) => super::military::grant_ship(r, w, actor, plot, n),
                ReinforceDistricts => {
                    if let Some(id) = self.city {
                        super::military::reinforce_districts(r, w, rt, actor, id, ids.musketman);
                    }
                }
                Grant(building) => {
                    let base = match building {
                        Building::Library => ids.library,
                        Building::University => ids.university,
                        Building::Market => ids.market,
                        Building::Bank => ids.bank,
                        Building::AncientWalls => ids.ancient_walls,
                        Building::MedievalWalls => ids.medieval_walls,
                        Building::Shipyard => ids.shipyard,
                        Building::Lighthouse => ids.lighthouse,
                        Building::Workshop => ids.workshop,
                        Building::Factory => ids.factory,
                    };
                    let k = replacement(base);
                    economy::construction::grant_building(r, w, rt, city(), k);
                }
                ExtraDistrict => w.edit_city(city(), |c| c.engineers.districts += 1),
                HousingAmenities(h, a) => w.edit_city(city(), |c| {
                    c.engineers.housing += h;
                    c.engineers.amenities += a;
                }),
                Appeal(a) => w.edit_city(city(), |c| c.engineers.appeal += a),
                RegionalProduction | RegionalEntertainment => {
                    w.edit_district(self.district.unwrap(), |d| {
                        d.extra_regional_range += 3;
                        if matches!(effect, RegionalProduction) {
                            d.extra_regional_production += 2;
                        } else {
                            d.extra_regional_entertainment += 1;
                        }
                    })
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
                        crate::economy::borders::annex(r, w, id, plot);
                    }
                }
                Gold(n) => w
                    .player_mut(actor)
                    .unwrap()
                    .change_gold(i64::from(speed.adjust(n)) * 100),
                GovernorTitle => {
                    let mut p = w.player_mut(actor).unwrap();
                    p.set_governor_titles(p.governor_titles.saturating_add(1));
                }
                Envoys(n) => {
                    let mut p = w.player_mut(actor).unwrap();
                    p.set_envoys_available(p.envoys_available.saturating_add(n));
                }
                TradeCapacity => {
                    let mut p = w.player_mut(actor).unwrap();
                    p.set_trade_capacity(p.trade_capacity.saturating_add(1));
                }
                IncomingGold => w.edit_city(city(), |c| c.incoming_trade_bonuses += 1),
                Trader => {
                    economy::construction::grant_in_city(r, w, city(), ids.trader);
                }
                BankSlots => {
                    let bank = replacement(ids.bank);
                    w.edit_city(city(), |c| {
                        // ChangeExtraGreatWorkSlots stores the bonus even if
                        // the separate free building grant failed.
                        c.medici_bank = Some(bank);
                        if c.has_building(bank) {
                            let venue = c6_state::works::Venue::Building(bank);
                            c.venues.retain(|&v| v != venue);
                            c.venues.push(venue);
                        }
                    });
                }
                GrantLuxury(..) | CopyResource => {
                    let (k, n) = match effect {
                        GrantLuxury(k, n) => (
                            match k {
                                Luxury::Perfume => ids.perfume,
                                Luxury::Cosmetics => ids.cosmetics,
                                Luxury::Jeans => ids.jeans,
                                Luxury::Toys => ids.toys,
                            },
                            n,
                        ),
                        CopyResource => (w.state().board().resource(plot).unwrap(), 1),
                        _ => unreachable!(),
                    };
                    w.player_mut(actor)
                        .unwrap()
                        .free_luxuries_mut()
                        .push((k, n));
                    economy::allocate_luxuries(r, w, actor);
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
                    w.retire_person(actor, bonus);
                }
                Technologies(n) => progression::grant_random_technologies(r, w, actor, n),
                Relic => progression::works::relic(
                    r,
                    w,
                    actor,
                    self.unit,
                    c6_state::works::RelicSource::Unspecified,
                ),
                AirSlot => w.edit_great_people(|gp| gp.extra_air_slot = self.district),
                Loyalty(n) => w.edit_city(city(), |c| c.military_loyalty += n),
                Convert => super::military::convert(r, w, rt, actor, plot),
                Form(rank) => {
                    let unit = self.target.unwrap();
                    crate::combat::formations::set_rank(r, w, unit, rank);
                }
                Promote => progression::experience::promote(r, w, self.target.unwrap()),
                TrainingAbility(ability) => {
                    let id = self.target.unwrap();
                    if ability.accepts(r.unit(w.state().units().get(id).unwrap().kind)) {
                        w.edit_unit_grants(id, |g| g.training.insert(ability));
                    }
                }
                Spawn(kind, promote) => {
                    super::military::reinforce(r, w, actor, plot, kind, promote)
                }
                Faith(n) => w
                    .player_mut(actor)
                    .unwrap()
                    .change_faith(i64::from(speed.adjust(n)) * 100),
                AdjacencyScience => {
                    w.edit_great_people(|gp| gp.holy_science = Some(self.district.unwrap()))
                }
                RevealOil => {
                    if w.player_mut(actor)
                        .unwrap()
                        .insert_revealed_resource(ids.oil)
                    {
                        crate::visibility::reveal_resource(r, w, actor, r.resource(ids.oil));
                    }
                }
                SurroundingScience(n) | ArtifactScience(n) => {
                    let n = speed.adjust(n);
                    let (amount, reps) = if matches!(effect, ArtifactScience(_)) {
                        (n * self.count, 1)
                    } else {
                        (n, self.count)
                    };
                    for _ in 0..reps {
                        progression::instant_science(r, w, actor, amount * 100);
                    }
                }
                Production(_) | PurchaseProduction | WonderProduction(..) => {
                    let city = city();
                    let amount = match effect {
                        Production(n) => speed.adjust(n),
                        WonderProduction(early, late) => {
                            let kind = w.state().board().wonder_site(plot).unwrap().kind;
                            speed.adjust(if r.wonder(kind).era <= c6_rules::Era::Classical {
                                early
                            } else {
                                late
                            })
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
                    if let Some(item) = economy::grant_production(r, w, rt, city, amount) {
                        events.push(GameEvent::ProductionCompleted { city, item });
                    }
                    if effect == PurchaseProduction {
                        w.player_mut(actor)
                            .unwrap()
                            .change_gold(-200 * i64::from(amount));
                    }
                }
            }
        }
        super::activated(r, w, self.unit);
        super::finish_activation(r, w, self.unit, expended);
    }
}
