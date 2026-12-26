//! Great Person action validation, execution and effects on nearby units.
use super::{CompiledRules, GameState, MovementPoints, PlayerId, StockIds, Unit, UnitId, WorldMut};
use crate::{GameEvent, SimRuntime, economy, progression};
use c6_core::{CityId, DistrictId};
use c6_rules::{
    DistrictRole, Era, Feature, Terrain, WorkKind,
    great_people::actions::{Action, Building, Effect, Site, Surrounding, Technology},
};
use c6_state::ProductionItem;

pub struct Activation {
    unit: UnitId,
    action: Action,
    district: Option<(DistrictId, CityId)>,
    count: i32,
}

pub fn prepare(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    unit: UnitId,
) -> Option<Activation> {
    let u = s.units().get(unit)?;
    if u.owner != actor || u.movement.is_zero() || u.charges == 0 {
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
    for other in rt.units_at(plot).filter_map(|id| s.units().get(id)) {
        if other.id == unit || other.owner != actor {
            continue;
        }
        let d = r.unit(other.kind);
        if !d.flags.is_trader
            && !d.flags.spy
            && d.layer_mask() == def.layer_mask()
            && d.domain == def.domain
            && d.formation == def.formation
        {
            return None;
        }
    }
    let mut district = None;
    let mut count = 0;
    match action.site {
        Site::Any => (),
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
            if city.owner != actor || b.owner(plot) != Some(actor) || !d.completed || d.pillaged {
                return None;
            }
            let required = match site {
                Site::District(role) => role,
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
            district = Some((id, d.city));
        }
    }
    Some(Activation {
        unit,
        action,
        district,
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

fn boosts<K>(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    n: Option<u8>,
    mut choices: Vec<(Era, u16, K)>,
    apply: fn(&CompiledRules, &mut WorldMut<'_>, PlayerId, K) -> bool,
) {
    choices.sort_unstable_by_key(|c| (c.0, c.1));
    for _ in 0..n.map_or(choices.len(), usize::from).min(choices.len()) {
        let i = if n.is_some() {
            w.gameplay_rng().draw_index(choices.len())
        } else {
            0
        };
        apply(r, w, owner, choices.remove(i).2);
    }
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
        use Effect::*;
        for &effect in self.action.effects {
            let p = w.state().players().get(actor).unwrap();
            match effect {
                Eurekas(..) | AllEurekas(_) => {
                    let (lo, hi, n) = match effect {
                        Eurekas(lo, hi, n) => (lo, hi, Some(n)),
                        AllEurekas(era) => (era, era, None),
                        _ => unreachable!(),
                    };
                    let choices = r
                        .techs
                        .iter()
                        .filter(|d| {
                            d.has_boost
                                && (lo..=hi).contains(&d.era)
                                && !p.has_tech(d.kind)
                                && !p.tech_boosts.contains(d.kind.index())
                        })
                        .map(|d| (d.era, d.collection_index, d.kind))
                        .collect();
                    boosts(r, w, actor, n, choices, progression::boost_tech);
                }
                Inspirations(lo, hi, n) => {
                    let choices = r
                        .civics
                        .iter()
                        .filter(|d| {
                            d.has_boost
                                && (lo..=hi).contains(&d.era)
                                && !p.has_civic(d.kind)
                                && !p.civic_boosts.contains(d.kind.index())
                        })
                        .map(|d| (d.era, d.collection_index, d.kind))
                        .collect();
                    boosts(r, w, actor, Some(n), choices, progression::boost_civic);
                }
                Eureka(tech) => {
                    progression::boost_tech(
                        r,
                        w,
                        actor,
                        match tech {
                            Technology::Chemistry => ids.chemistry,
                            Technology::Mathematics => ids.mathematics,
                            Technology::Computers => ids.computers,
                        },
                    );
                }
                Grant(building) => {
                    let base = match building {
                        Building::Library => ids.library,
                        Building::University => ids.university,
                    };
                    let k = p
                        .unique_buildings
                        .iter_ones()
                        .find_map(|i| {
                            (r.buildings[i].replaces == Some(base)).then_some(r.buildings[i].kind)
                        })
                        .unwrap_or(base);
                    let city = self.district.unwrap().1;
                    if !w.state().cities().get(city).unwrap().has_building(k) {
                        economy::complete_item(r, w, rt, city, ProductionItem::Building(k));
                    }
                }
                Retire(legacy) => {
                    w.player_mut(actor)
                        .unwrap()
                        .gp_bonuses
                        .insert(legacy as usize);
                }
                Faith(n) => w.player_mut(actor).unwrap().faith += i64::from(n) * 100,
                AdjacencyScience => {
                    w.edit_great_people(|gp| gp.holy_science = Some(self.district.unwrap().0))
                }
                RevealOil => {
                    w.player_mut(actor)
                        .unwrap()
                        .revealed_resources
                        .insert(ids.oil.index());
                }
                SurroundingScience(n) | ArtifactScience(n) => {
                    let (amount, reps) = if matches!(effect, ArtifactScience(_)) {
                        (n * self.count, 1)
                    } else {
                        (n, self.count)
                    };
                    for _ in 0..reps {
                        if let Some(tech) = progression::credit_science(r, w, actor, amount * 100) {
                            events.push(GameEvent::TechCompleted {
                                player: actor,
                                tech,
                            });
                        }
                    }
                }
                Production(n) => {
                    let city = self.district.unwrap().1;
                    if let Some(item) = economy::credit_production(r, w, rt, city, n * 100) {
                        w.edit_city(city, |c| {
                            c.production_overflow = 0;
                            c.overflow_fraction = 0;
                        });
                        events.push(GameEvent::ProductionCompleted { city, item });
                    }
                }
            }
        }
        if w.state().units().get(self.unit).unwrap().charges == 1 {
            w.remove_unit(self.unit);
        } else {
            w.edit_unit(self.unit, |u| {
                u.charges -= 1;
                u.movement = MovementPoints::ZERO;
            });
        }
    }
}
