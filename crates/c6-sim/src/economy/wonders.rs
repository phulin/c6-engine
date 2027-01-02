//! Construction rewards and effects that reattach on acquisition or repair.
use crate::WorldMut;
use crate::progression;
use c6_core::{CityId, EntityId, PlayerId, PlotId, WonderKind};
use c6_rules::WonderReward::*;

pub(super) fn reward(world: &mut WorldMut<'_>, city: CityId, kind: WonderKind, plot: PlotId) {
    let rules = world.rules();
    let owner = world.state().cities().get(city).unwrap().owner;
    change_existing(world, owner, kind, true);
    if rules.wonder(kind).bridge {
        bridge_approaches(world, plot);
    }
    for &reward in &rules.wonder(kind).rewards {
        match reward {
            ProphetOrApostle(apostle) => {
                progression::great_people::initialize(world);
                if progression::great_people::can_earn_here(
                    world.state(),
                    owner,
                    c6_rules::GreatPersonClass::Prophet,
                ) {
                    progression::great_people::free_prophet(world, owner);
                } else {
                    super::construction::grant_in_city(world, city, apostle);
                }
            }
            // Both military and civilian free units follow city creation,
            // including replacement, placement and progressive purchase cost.
            Units(k, n) | MilitaryUnits(k, n) => {
                for _ in 0..n {
                    if !super::construction::grant_in_city(world, city, k) {
                        break;
                    }
                }
            }
            CheapestBuildingOverseas => {
                let player = world.state().players().get(owner).unwrap();
                let capital = world.state().cities().get(player.capital);
                let home = capital.map(|capital| {
                    player
                        .home_continent
                        .unwrap_or_else(|| world.state().board().continent(capital.plot))
                });
                for id in player.cities.clone() {
                    let Some(c) = world.state().cities().get(id) else {
                        continue;
                    };
                    if Some(world.state().board().continent(c.plot)) == home {
                        continue;
                    }
                    // GrantFreeCheapestBuilding uses base cost and collection
                    // order. Palace is the sole player-limited regular building.
                    let chosen = rules
                        .available_buildings()
                        .filter(|b| !b.palace && !c.has_building(b.kind))
                        .filter(|b| {
                            super::can_produce(
                                world.state(),
                                id,
                                crate::state::ProductionItem::Building(b.kind),
                            )
                            .is_ok()
                        })
                        .min_by_key(|b| (b.cost, b.collection_index));
                    // GrantFreeCheapestBuilding passes the center as the explicit
                    // location. PreCreateBuilding checks that location only after
                    // selection. An incompatible winner gets no second choice.
                    if let Some(b) =
                        chosen.filter(|b| b.district == c6_core::DistrictKind::CityCenter)
                    {
                        super::construction::finish_building_grant(
                            world,
                            id,
                            crate::state::ProductionItem::Building(b.kind),
                            false,
                        );
                    }
                }
            }
            GoldPercent(pct) => {
                world.multiply_gold_balance_percent(owner, pct);
            }
            VictoryPoints(n) => {
                world.change_diplomatic_victory_points(owner, i32::from(n));
            }
            GovernorTitles(n) => {
                world.add_governor_titles(owner, n);
            }
            Envoys(n) => {
                world.increase_envoys(owner, n);
            }
            PopulationAllCities {
                amount,
                inspiration,
            } => {
                for id in world.state().players().get(owner).unwrap().cities.clone() {
                    progression::religion::benefits::change_population(
                        world,
                        id,
                        world
                            .cities()
                            .get(id)
                            .unwrap()
                            .population
                            .saturating_add(amount),
                    );
                }
                progression::boosts::empire_population(world, owner, inspiration);
            }
            AmenitiesFromLakes => {
                // A permanent construction grant counts the wonder tile
                // itself and each lake tile on the ring, regardless of owner.
                let b = world.state().board();
                let count = b
                    .geometry()
                    .neighbors_raw(plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .chain([plot])
                    .filter(|&p| b.feature(p) == c6_rules::Feature::Lake)
                    .count() as u8;
                world.add_city_wonder_amenities(city, count);
            }
            PromoteArmy => {
                let units = world.state().players().get(owner).unwrap().units.clone();
                for id in units {
                    progression::experience::promote(world, id);
                }
                crate::espionage::promote_roster(world, owner);
            }
            Inspiration(era) => {
                progression::boosts::inspirations(world, owner, era, era, Some(1));
            }
            EurekasThrough(era) => {
                progression::boosts::eurekas(world, owner, c6_rules::Era::Ancient, era, None);
            }
            FreeResearch { civic, count } => grant_research(world, owner, civic, count),
        }
    }
}

// Both awards draw without replacement from the same initial list, even
// if the first completion unlocks new research. A singleton still draws.
fn grant_research(w: &mut WorldMut<'_>, owner: PlayerId, civic: bool, count: u8) {
    let r = w.rules();
    if civic {
        let mut pool: Vec<_> = r
            .civics
            .iter()
            .filter(|c| {
                !w.state().players().get(owner).unwrap().has_civic(c.kind)
                    && progression::can_research_civic(w.state(), owner, c.kind)
            })
            .collect();
        pool.sort_unstable_by_key(|c| c.collection_index);
        for _ in 0..usize::from(count).min(pool.len()) {
            let c = pool.remove(w.draw_gameplay_index(pool.len()));
            progression::grant_civic(w, owner, c.kind);
        }
        progression::expire_policies(w, owner);
    } else {
        progression::grant_random_technologies(w, owner, count);
    }
}

// Roads include the bridge itself and passable approaches of any owner.
pub(crate) fn bridge_approaches(w: &mut WorldMut<'_>, plot: PlotId) {
    use c6_core::{Direction, RouteTier};
    let ring = w.state().board().geometry().neighbors_raw(plot);
    for p in ring
        .into_iter()
        .filter_map(PlotId::into_option)
        .chain([plot])
    {
        let b = w.state().board();
        if (p == plot
            || b.is_passable_land(p)
            || crate::movement::infrastructure::dual_domain(w.state(), p))
            && b.route_tier(p) < RouteTier::Modern
        {
            w.set_route(p, RouteTier::Modern);
        }
    }
    for dir in Direction::ALL {
        let b = w.state().board();
        let Some(approach) = b.geometry().neighbor(plot, dir) else {
            continue;
        };
        let toward = dir.opposite();
        if b.terrain(approach).is_water()
            || !b.has_cliff_edge(approach, toward)
            || !b
                .geometry()
                .neighbor(plot, toward)
                .is_some_and(|p| !b.terrain(p).is_water())
        {
            continue;
        }
        // MapRemoveCliffsInDirection calls SetCliffOnEdge from the land
        // approach. For edges stored on the other tile XP2 looks one
        // step *away* from the bridge (Windows 64 and 71).
        if let Some(outward) = b.geometry().neighbor(approach, dir) {
            match toward {
                Direction::East | Direction::SouthEast | Direction::SouthWest => {
                    w.clear_cliff(approach, toward);
                }
                _ => w.clear_cliff(outward, dir),
            }
        }
    }
}

// The permanent ability stays on the unit. Charge modifiers instead
// update the live pool in both directions, retiring exhausted civilians.
pub(crate) fn change_existing(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: WonderKind,
    gained: bool,
) {
    let r = w.rules();
    use c6_rules::Channel;
    let d = r.wonder(kind);
    if !gained {
        if r.suzerainty_wonder == Some(kind)
            && let Some(host) = w.state().wonder_city(kind)
        {
            super::envoys::retract_wonder(w, owner, host);
        }
        progression::government::retract_city_modifiers(
            w,
            owner,
            c6_rules::ModifierSource::Wonder(kind),
        );
    }
    if let Some(class) = d.extra_person_charge {
        progression::great_people::adjust_charges(w, owner, class, gained);
    }
    let charge = d
        .modifiers
        .iter()
        .find(|m| matches!(m.channel, Channel::BuilderCharges | Channel::SpreadCharges));
    if charge.is_none()
        && (!gained
            || !r
                .units
                .iter()
                .any(|u| u.wonder_training.is_some_and(|(k, _)| k == kind)))
    {
        return;
    }
    for id in w.state().players().get(owner).unwrap().units.clone() {
        let Some(u) = w.state().units().get(id) else {
            continue;
        };
        let def = r.unit(u.kind);
        if gained
            && let Some((wonder, t)) = def.wonder_training
            && wonder == kind
        {
            w.add_unit_training(id, t);
            continue;
        }
        let Some(m) = charge else {
            continue;
        };
        let c6_rules::ModifierOp::Add(amount) = m.op else {
            continue;
        };
        let applies = if m.channel == Channel::BuilderCharges {
            def.flags.can_improve
        } else {
            u.charges > 0 && (def.flags.can_spread_religion || def.flags.requires_inquisition)
        };
        if applies {
            let delta = if gained { amount } else { -amount };
            let n = if m.channel == Channel::BuilderCharges {
                w.change_build_charges(id, delta)
            } else {
                let n = (i32::from(u.charges) + delta).clamp(0, 255) as u8;
                w.set_unit_charges(id, n);
                n
            };
            if n == 0 && def.melee == 0 {
                w.delay_unit_death(id);
            }
        }
    }
}

/// SetPillaged dispatches the building signal independently of its
/// district. A second blast clears production credit again but does
/// not dispatch a second loss of modifiers.
pub(crate) fn set_damage(w: &mut WorldMut<'_>, plot: PlotId, damaged: bool) {
    let r = w.rules();
    use crate::progression::government::{Layout, changes_slots};
    let s = w.state();
    let Some(kind) = s.board().wonder(plot) else {
        return;
    };
    let Some(city) = s.wonder_city(kind) else {
        return;
    };
    let Some(owner) = s.cities().get(city).map(|c| c.owner) else {
        return;
    };
    if s.board().wonder_pillaged(kind) == damaged {
        if damaged {
            w.set_wonder_pillaged(plot, true);
        }
        return;
    }
    let layout = changes_slots(r.wonder(kind)).then(|| Layout::before(s, owner));
    let guarantees = crate::diplomacy::loyalty::Guarantees::before(s, r.wonder(kind));
    w.set_wonder_pillaged(plot, damaged);
    guarantees.resolve(w);
    change_existing(w, owner, kind, !damaged);
    if !damaged {
        if r.wonder(kind).bridge {
            bridge_approaches(w, plot);
        }
        progression::choices::wonder_acquired(w, city, kind);
    }
    if let Some(layout) = layout {
        layout.rebuild(w);
    }
}
