//! Construction-only grants. Capturing an existing wonder never repeats them.
use crate::progression;
use c6_core::{CityId, EntityId, PlayerId, PlotId, WonderKind};
use c6_rules::{CompiledRules, WonderReward::*};
use c6_state::WorldMut;

pub(super) fn reward(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &crate::SimRuntime,
    city: CityId,
    kind: WonderKind,
    plot: PlotId,
) {
    let owner = world.state().cities().get(city).unwrap().owner;
    change_existing(rules, world, owner, kind, true);
    if rules.wonder(kind).bridge {
        bridge_approaches(rules, world, plot);
    }
    if let Some(class) = rules.wonder(kind).extra_person_charge {
        progression::great_people::adjust_charges(rules, world, owner, class, true);
    }
    // The new wonder has already entered this city's ownership. It can
    // grant envoys for its own completion as well as later local wonders.
    let envoys: u16 = rules
        .wonders
        .iter()
        .filter(|d| {
            d.envoys_per_local_wonder != 0 && world.state().wonder_city(d.kind) == Some(city)
        })
        .map(|d| d.envoys_per_local_wonder)
        .sum();
    if envoys != 0 {
        let mut player = world.player_mut(owner).unwrap();
        player.set_envoys_available(player.envoys_available.saturating_add(envoys));
    }
    for &reward in &rules.wonder(kind).rewards {
        match reward {
            ProphetOrApostle(apostle) => {
                if !progression::great_people::free_prophet(rules, world, owner) {
                    super::construction::grant_in_city(rules, world, city, apostle);
                }
            }
            // Both military and civilian free units follow city creation,
            // including replacement, placement and progressive purchase cost.
            Units(k, n) | MilitaryUnits(k, n) => {
                for _ in 0..n {
                    if !super::construction::grant_in_city(rules, world, city, k) {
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
                        .buildings
                        .iter()
                        .filter(|b| !b.palace && !c.has_building(b.kind))
                        .filter(|b| {
                            super::can_produce(
                                rules,
                                world.state(),
                                id,
                                c6_state::ProductionItem::Building(b.kind),
                            )
                            .is_ok()
                        })
                        .min_by_key(|b| (b.cost, b.collection_index));
                    if let Some(b) = chosen {
                        super::construction::finish_funded(
                            rules,
                            world,
                            runtime,
                            id,
                            c6_state::ProductionItem::Building(b.kind),
                        );
                    }
                }
            }
            GoldPercent(pct) => {
                let mut p = world.player_mut(owner).unwrap();
                p.set_gold(p.gold.saturating_add(p.gold.saturating_mul(pct) / 100));
            }
            VictoryPoints(n) => {
                let mut p = world.player_mut(owner).unwrap();
                p.set_diplomatic_victory_points(p.diplomatic_victory_points.saturating_add(n));
            }
            GovernorTitles(n) => {
                let mut p = world.player_mut(owner).unwrap();
                p.set_governor_titles(p.governor_titles.saturating_add(n));
            }
            Envoys(n) => {
                let mut p = world.player_mut(owner).unwrap();
                p.set_envoys_available(p.envoys_available.saturating_add(n));
            }
            PopulationAllCities {
                amount,
                inspiration,
            } => {
                for id in world.state().players().get(owner).unwrap().cities.clone() {
                    progression::religion::benefits::change(rules, world, id, |c| {
                        c.population = c.population.saturating_add(amount)
                    });
                    super::reassign_citizens(rules, world, id);
                }
                progression::boosts::empire_population(rules, world, owner, inspiration);
                super::reconcile_luxury_amenities(rules, world);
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
                world.edit_city(city, |c| c.wonder_amenities += count);
            }
            PromoteArmy => {
                let units = world.state().players().get(owner).unwrap().units.clone();
                for id in units {
                    world.edit_unit(id, |u| {
                        if rules.unit(u.kind).earns_experience() && !u.can_promote() {
                            u.xp = u.xp.max(u.xp_for_next_level());
                        }
                    });
                }
            }
            Inspiration(era) => {
                let p = world.state().players().get(owner).unwrap();
                let pool = rules
                    .civics
                    .iter()
                    .filter(|c| {
                        c.era == era
                            && c.has_boost
                            && !p.has_civic(c.kind)
                            && !p.civic_boosts.contains(c.kind.index())
                    })
                    .map(|c| (c.era, c.collection_index, c.kind))
                    .collect();
                progression::great_people::actions::boosts(
                    rules,
                    world,
                    owner,
                    Some(1),
                    pool,
                    progression::boost_civic,
                );
            }
            EurekasThrough(era) => {
                for t in rules.techs.iter().filter(|t| t.era <= era) {
                    progression::boost_tech(rules, world, owner, t.kind);
                }
            }
            FreeResearch { civic, count } => grant_research(rules, world, owner, civic, count),
        }
    }
}

// Both awards draw without replacement from the same initial list, even
// if the first completion unlocks new research. A singleton still draws.
fn grant_research(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    civic: bool,
    count: u8,
) {
    if civic {
        let mut pool: Vec<_> = r
            .civics
            .iter()
            .filter(|c| {
                !w.state().players().get(owner).unwrap().has_civic(c.kind)
                    && progression::can_research_civic(r, w.state(), owner, c.kind)
            })
            .collect();
        pool.sort_unstable_by_key(|c| c.collection_index);
        for _ in 0..usize::from(count).min(pool.len()) {
            let c = pool.remove(w.gameplay_rng().draw_index(pool.len()));
            if w.state().players().get(owner).unwrap().has_civic(c.kind) {
                continue;
            }
            let total = progression::scaled_research_cost(
                w.state().civic_node(c).cost,
                c.era,
                w.state().world_era(),
            );
            let mut p = w.player_mut(owner).unwrap();
            let cost = total - p.civic_progress[c.kind.index()];
            let (old, overflow) = (p.current_civic, p.culture_overflow);
            p.set_current_civic(Some(c.kind));
            p.set_culture_overflow(0);
            progression::credit_culture(r, w, owner, cost.max(1));
            let mut p = w.player_mut(owner).unwrap();
            p.set_current_civic(old.filter(|&k| k != c.kind));
            p.set_culture_overflow(overflow);
        }
    } else {
        let mut pool: Vec<_> = r
            .techs
            .iter()
            .filter(|t| {
                !w.state().players().get(owner).unwrap().has_tech(t.kind)
                    && progression::can_research_tech(r, w.state(), owner, t.kind)
            })
            .collect();
        pool.sort_unstable_by_key(|t| t.collection_index);
        for _ in 0..usize::from(count).min(pool.len()) {
            let t = pool.remove(w.gameplay_rng().draw_index(pool.len()));
            if !w.state().players().get(owner).unwrap().has_tech(t.kind) {
                progression::grant_technology(r, w, owner, t.kind);
            }
        }
    }
}

// Roads include the bridge itself and passable approaches of any owner.
// Only cliffs facing the bridge on an axis with two land ends disappear.
fn bridge_approaches(r: &CompiledRules, w: &mut WorldMut<'_>, plot: PlotId) {
    use c6_core::{Direction, RouteTier};
    let ring = w.state().board().geometry().neighbors_raw(plot);
    for p in ring
        .into_iter()
        .filter_map(PlotId::into_option)
        .chain([plot])
    {
        let b = w.state().board();
        if (b.is_passable_land(p) || crate::movement::infrastructure::dual_domain(r, w.state(), p))
            && b.route_tier(p) < RouteTier::Modern
        {
            w.set_route(p, RouteTier::Modern);
        }
    }
    for dir in Direction::ALL {
        let b = w.state().board();
        if [dir, dir.opposite()].iter().all(|&d| {
            b.geometry()
                .neighbor(plot, d)
                .is_some_and(|p| !b.terrain(p).is_water())
        }) {
            w.clear_cliff(plot, dir);
        }
    }
}

// The permanent ability stays on the unit. Charge modifiers instead
// update the live pool in both directions, retiring exhausted civilians.
pub(crate) fn change_existing(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: WonderKind,
    gained: bool,
) {
    use c6_rules::Channel;
    let d = r.wonder(kind);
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
            w.edit_unit_grants(id, |g| g.training.insert(t));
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
            let n = (i32::from(u.charges) + delta).clamp(0, 255) as u8;
            if n == 0 && def.melee == 0 {
                w.remove_unit(id);
            } else {
                w.edit_unit(id, |u| u.charges = n);
            }
        }
    }
}
