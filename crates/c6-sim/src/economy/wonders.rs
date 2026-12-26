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
                    super::construction::grant_unit(rules, world, None, city, apostle);
                }
            }
            Units(k, n) => {
                for _ in 0..n {
                    // Previous rewards in this batch may have filled the city center.
                    super::construction::grant_unit(rules, world, None, city, k);
                }
            }
            MilitaryUnits(k, n) => {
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
                        if rules.unit(u.kind).is_combat() {
                            u.xp = u.xp.max(u.xp_for_next_level());
                        }
                    });
                }
            }
            EurekasThrough(era) => {
                for t in rules.techs.iter().filter(|t| t.era <= era) {
                    progression::boost_tech(rules, world, owner, t.kind);
                }
            }
            FreeResearch { civic, count } => {
                for _ in 0..count {
                    grant_research(rules, world, owner, civic);
                }
            }
        }
    }
}

// Complete a random eligible entry through the normal research path without
// consuming the player's overflow. Granted civic progress counts toward lifetime culture.
fn grant_research(rules: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId, civic: bool) {
    let era = w.state().world_era();
    if civic {
        let choices: Vec<_> = rules
            .civics
            .iter()
            .filter(|c| {
                !c.repeatable && progression::can_research_civic(rules, w.state(), owner, c.kind)
            })
            .collect();
        if choices.is_empty() {
            return;
        }
        let c = choices[w.gameplay_rng().below(choices.len() as u32) as usize];
        let total = progression::scaled_research_cost(w.state().civic_node(c).cost, c.era, era);
        let mut p = w.player_mut(owner).unwrap();
        let cost = total - p.civic_progress[c.kind.index()];
        let (old, overflow) = (p.current_civic, p.culture_overflow);
        p.set_current_civic(Some(c.kind));
        p.set_culture_overflow(0);
        progression::credit_culture(rules, w, owner, cost.max(1));
        let mut p = w.player_mut(owner).unwrap();
        p.set_current_civic(old.filter(|&k| k != c.kind));
        p.set_culture_overflow(overflow);
    } else {
        let choices: Vec<_> = rules
            .techs
            .iter()
            .filter(|t| {
                !t.repeatable && progression::can_research_tech(rules, w.state(), owner, t.kind)
            })
            .collect();
        if choices.is_empty() {
            return;
        }
        let t = choices[w.gameplay_rng().below(choices.len() as u32) as usize];
        progression::grant_technology(rules, w, owner, t.kind);
    }
}
