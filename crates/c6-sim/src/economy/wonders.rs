//! Construction-only grants. Capturing an existing wonder never repeats them.
use crate::{SimRuntime, progression};
use c6_core::{CityId, PlayerId, WonderKind};
use c6_rules::{CompiledRules, WonderReward::*};
use c6_state::WorldMut;

pub(super) fn reward(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    kind: WonderKind,
) {
    let owner = world.state().cities().get(city).unwrap().owner;
    for &reward in &rules.wonder(kind).rewards {
        match reward {
            Units(k, n) => {
                for _ in 0..n {
                    // Previous rewards in this batch may have filled the city center.
                    let runtime = SimRuntime::rebuild(world.state());
                    super::construction::grant_unit(rules, world, &runtime, city, k);
                }
            }
            GoldPercent(pct) => {
                let mut p = world.player_mut(owner).unwrap();
                p.gold = p.gold.saturating_add(p.gold.saturating_mul(pct) / 100);
            }
            VictoryPoints(n) => {
                let mut p = world.player_mut(owner).unwrap();
                p.diplomatic_victory_points = p.diplomatic_victory_points.saturating_add(n);
            }
            GovernorTitles(n) => {
                let mut p = world.player_mut(owner).unwrap();
                p.governor_titles = p.governor_titles.saturating_add(n);
            }
            Envoys(n) => {
                let mut p = world.player_mut(owner).unwrap();
                p.envoys_available = p.envoys_available.saturating_add(n);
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
// consuming the player's overflow, or adding to lifetime culture.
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
        let mut p = w.player_mut(owner).unwrap();
        let cost = progression::scaled_research_cost(c.cost, c.era, era)
            - p.civic_progress[c.kind.index()];
        let (old, overflow, lifetime) = (p.current_civic, p.culture_overflow, p.lifetime_culture);
        p.current_civic = Some(c.kind);
        p.culture_overflow = 0;
        drop(p);
        progression::credit_culture(rules, w, owner, cost.max(1));
        let mut p = w.player_mut(owner).unwrap();
        p.current_civic = old.filter(|&k| k != c.kind);
        p.culture_overflow = overflow;
        p.lifetime_culture = lifetime;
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
        let mut p = w.player_mut(owner).unwrap();
        let cost =
            progression::scaled_research_cost(t.cost, t.era, era) - p.tech_progress[t.kind.index()];
        let (old, overflow) = (p.current_tech, p.science_overflow);
        p.current_tech = Some(t.kind);
        p.science_overflow = 0;
        drop(p);
        progression::credit_science(rules, w, owner, cost.max(1));
        let mut p = w.player_mut(owner).unwrap();
        p.current_tech = old.filter(|&k| k != t.kind);
        p.science_overflow = overflow;
    }
}
