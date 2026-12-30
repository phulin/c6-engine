//! Tribal village entry. Draw a category before drawing a reward. In particular,
//! an exhausted research tree does not invalidate a science or culture roll.
use crate::WorldMut;
use crate::{
    economy::{construction, stockpile, trade},
    progression::{self, ages, experience, works},
};
use c6_core::{CityId, PlayerId, PlotId, ResourceKind, UnitId};
use c6_rules::{
    CompiledRules,
    villages::{Category, Choice, Reward, Villages},
};
use crate::state::{GameState, Player, PlayerKind, Unit};

fn strategic(
    r: &CompiledRules,
    s: &GameState,
    p: &Player,
    table: &Villages,
) -> Option<ResourceKind> {
    let cap = stockpile::capacity(r, s, p);
    // Definition order breaks ties in favor of the last equally advanced resource.
    table
        .strategics
        .iter()
        .copied()
        .filter(|&k| s.sees_resource(p, r.resource(k)) && stockpile::available(p, k) < cap)
        .max_by_key(|&k| r.resource(k).reveal_tech.map(|t| r.tech(t).era))
}

struct Visit<'a> {
    rules: &'a CompiledRules,
    state: &'a GameState,
    player: &'a Player,
    unit: Option<&'a Unit>,
    plot: PlotId,
    resource: Option<ResourceKind>,
}

impl Visit<'_> {
    fn eligible(&self, c: &Choice) -> bool {
        let (r, s, p, u) = (self.rules, self.state, self.player, self.unit);
        if c.weight == 0
            || (s.start_era() == c6_rules::Era::Ancient
                && s.turn() < s.game_speed().adjust(c.turn as i32) as u32)
            || (c.needs_city && p.cities.is_empty())
        {
            return false;
        }
        // XP2's plot branch checks RequiresUnit, turn, city and relic space.
        // Contact and stockpile capacity are checked only in the unit branch.
        let Some(u) = u else {
            return !c.reward.requires_unit()
                && (c.reward != Reward::Relic
                    || works::relic_slot(r, s, p.id, self.plot).is_some());
        };
        match c.reward {
            Reward::Relic => works::relic_slot(r, s, p.id, u.plot).is_some(),
            Reward::Experience(_) => experience::eligible(r, u),
            Reward::Heal { divisor, .. } => Unit::MAX_HP - u.hp >= Unit::MAX_HP / divisor,
            Reward::Trader(_) => {
                trade::trade_capacity(r, s, p.id) > trade::active_route_count(s, p.id)
            }
            Reward::Envoy => s.players().iter().any(|(id, other)| {
                other.alive
                    && other.kind == PlayerKind::CityState
                    && s.diplomacy().has_met(p.id, id)
            }),
            Reward::Strategic(_) => self.resource.is_some(),
            _ => true,
        }
    }

    fn candidates(&self, table: &Villages) -> Vec<(Category, u32, Vec<Choice>)> {
        Category::TRIBAL
            .into_iter()
            .filter_map(|category| {
                let choices: Vec<_> = table.choices[category as usize]
                    .iter()
                    .filter(|c| self.eligible(c))
                    .copied()
                    .collect();
                let weight = category.weight(
                    self.player.village_history.count(category),
                    self.rules.content,
                );
                (!choices.is_empty()).then_some((category, weight, choices))
            })
            .collect()
    }
}

fn weighted<T>(w: &mut WorldMut<'_>, choices: &[T], weight: impl Fn(&T) -> u32) -> usize {
    let total: u32 = choices.iter().map(&weight).sum();
    let mut roll = w.gameplay_rng().draw_index(total as usize) as u32;
    choices
        .iter()
        .position(|item| {
            let n = weight(item);
            if roll < n {
                return true;
            }
            roll -= n;
            false
        })
        .unwrap()
}

pub(crate) fn enter(r: &CompiledRules, w: &mut WorldMut<'_>, plot: PlotId, mover: UnitId) -> bool {
    let s = w.state();
    if !s.board().has_goody(plot) {
        return false;
    }
    let Some(u) = super::activating_unit(r, s, mover) else {
        return false;
    };
    // Meteor claims have their own site report. The return value is
    // reserved for the movement/combat VillageClaimed event.
    if s.board().has_meteor(plot) {
        meteor(r, w, plot, u.owner, Some(*u));
        return false;
    }
    activate(r, w, plot, u.owner, Some(*u))
}

pub(crate) fn annex(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    plot: PlotId,
    owner: PlayerId,
) -> bool {
    activate(r, w, plot, owner, None)
}

fn activate(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    plot: PlotId,
    owner: PlayerId,
    unit: Option<Unit>,
) -> bool {
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    if p.kind != PlayerKind::Major {
        return false;
    }
    let Some(table) = &r.villages else {
        return false;
    };
    let resource = strategic(r, s, p, table);
    let visit = Visit {
        rules: r,
        state: s,
        player: p,
        unit: unit.as_ref(),
        plot,
        resource,
    };
    let groups = visit.candidates(table);
    let human = p.human_difficulty.is_some();
    if !groups.is_empty() {
        let (category, _, choices) = &groups[weighted(w, &groups, |g| g.1)];
        let reward = choices[weighted(w, choices, |c| c.weight)].reward;
        w.player_mut(owner)
            .unwrap()
            .village_history_mut()
            .record(*category);
        ages::record_with_rules(r, w, owner, ages::Moment::Village);
        progression::archaeology::remember(
            w,
            owner,
            unit.as_ref().map_or(plot, |u| u.plot),
            crate::state::archaeology::Source::Village,
            None,
        );
        use crate::state::reports::{VillageReward, VillageTrigger};
        let trigger = match unit {
            Some(u) => Some(VillageTrigger::Unit(u.id)),
            None => w.state().board().city_owner(plot).map(VillageTrigger::City),
        };
        let nearest_city = apply(r, w, owner, unit.as_ref(), resource, reward);
        // OnUnitTriggerGoodyHut resolves the reward (including city
        // creation callbacks for free units) before the Scout earns XP.
        if let Some(u) = unit
            && human
        {
            experience::recon(r, w, u.id, table.recon_experience);
            w.check_promotion_notification(u.id);
        }
        if let Some(trigger) = trigger {
            w.report_village_reward(VillageReward {
                player: owner,
                plot,
                trigger,
                category: *category,
                reward,
                nearest_city,
            });
        }
    }
    w.take_goody(plot)
}

fn nearest(s: &GameState, unit: &Unit) -> CityId {
    if s.board().owner(unit.plot) == Some(unit.owner)
        && let Some(city) = s.board().city_owner(unit.plot)
    {
        return city;
    }
    s.players()
        .get(unit.owner)
        .unwrap()
        // Cities::FindClosest keeps the first equally close city in local slot order.
        .cities_in_slot_order()
        .min_by_key(|&city| {
            s.board()
                .geometry()
                .distance(unit.plot, s.cities().get(city).unwrap().plot)
        })
        .expect("city reward requires a city")
}

fn apply(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    unit: Option<&Unit>,
    resource: Option<ResourceKind>,
    reward: Reward,
) -> Option<CityId> {
    let required_unit = || unit.expect("unit-only reward selected without unit");
    let s = w.state();
    let speed = s.game_speed();
    let grant = |n: u16| i64::from(speed.adjust(i32::from(n))) * 100;
    match reward {
        Reward::Gold(n) => *w.player_mut(owner).unwrap().gold_mut() += grant(n),
        Reward::Faith(n) => *w.player_mut(owner).unwrap().faith_mut() += grant(n),
        Reward::Favor(n) => w.player_mut(owner).unwrap().change_diplomatic_favor(n),
        Reward::Envoy => {
            let mut player = w.player_mut(owner).unwrap();
            player.set_envoys_available(player.envoys_available + 1);
        }
        Reward::GovernorTitle => {
            let mut player = w.player_mut(owner).unwrap();
            player.set_governor_titles(player.governor_titles + 1);
        }
        Reward::Strategic(n) => {
            // The cap gates selection. ChangeResourceAmount credits the full grant.
            if let Some(resource) = resource {
                w.player_mut(owner).unwrap().strategic_stock_mut()[resource.index()] +=
                    speed.adjust(i32::from(n));
                crate::economy::allocate_luxuries(r, w, owner);
            }
        }
        Reward::Experience(n) => experience::change(w, required_unit().id, n),
        Reward::Heal { amount, .. } => w.edit_unit(required_unit().id, |u| {
            u.hp = (u.hp + amount).min(Unit::MAX_HP)
        }),
        Reward::Population { inspiration } => {
            let city = nearest(s, required_unit());
            progression::religion::benefits::change(r, w, city, |c| c.population += 1);
            progression::boosts::empire_population(r, w, owner, inspiration);
            return Some(city);
        }
        Reward::BestUnit(class) => {
            let city = nearest(s, required_unit());
            let center = s.cities().get(city).unwrap().plot;
            // GrantFreeUnitByClass uses the owner's trainable roster,
            // including exclusions for replaced base units.
            if let Some(id) =
                construction::grant_best_unit(r, w, city, center, |d| d.promotion_class == class)
            {
                // The village grants a scout during the active player's turn.
                // Windows spends its movement before placing it in the city.
                super::finish_unit_moves(w, id);
            }
            return Some(city);
        }
        Reward::Trader(k) | Reward::Unit(k) => {
            let city = nearest(s, required_unit());
            let kind = s
                .players()
                .get(owner)
                .and_then(|p| r.leader(p.leader))
                .map_or(k, |l| l.unit(k));
            if let Some(id) =
                construction::grant_formation(r, w, city, kind, c6_rules::MilitaryFormation::Single)
            {
                // XP2 finishes the new unit before deployment, including
                // civilian gifts (Windows Standard, event 18375).
                super::finish_unit_moves(w, id);
            }
            return Some(city);
        }
        Reward::Relic => works::relic(
            r,
            w,
            owner,
            UnitId::NONE,
            crate::state::works::RelicSource::TribalVillage,
        ),
        Reward::Technology => progression::grant_random_technologies(r, w, owner, 1),
        Reward::Eurekas(n) => eurekas(r, w, owner, n),
        Reward::Inspirations(n) => inspirations(r, w, owner, n),
    }
    None
}

pub(crate) fn eurekas(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId, n: u8) {
    let p = w.state().players().get(owner).unwrap();
    boosts(
        r,
        w,
        owner,
        n,
        r.techs
            .iter()
            .filter(|d| {
                d.has_boost && !p.has_tech(d.kind) && !p.tech_boosts.contains(d.kind.index())
            })
            .map(|d| (d.era, d.collection_index, d.kind))
            .collect(),
        progression::boost_tech,
    )
}
pub(crate) fn inspirations(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId, n: u8) {
    let p = w.state().players().get(owner).unwrap();
    boosts(
        r,
        w,
        owner,
        n,
        r.civics
            .iter()
            .filter(|d| {
                d.has_boost && !p.has_civic(d.kind) && !p.civic_boosts.contains(d.kind.index())
            })
            .map(|d| (d.era, d.collection_index, d.kind))
            .collect(),
        progression::boost_civic,
    )
}
// Both draws use the same earliest eligible era, even if only one item remains.
fn boosts<K>(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    n: u8,
    mut choices: Vec<(c6_rules::Era, u16, K)>,
    apply: fn(&CompiledRules, &mut WorldMut<'_>, PlayerId, K) -> bool,
) {
    let Some(earliest) = choices.iter().map(|c| c.0).min() else {
        return;
    };
    choices.retain(|c| c.0 == earliest);
    choices.sort_unstable_by_key(|c| c.1);
    for _ in 0..usize::from(n).min(choices.len()) {
        let i = w.gameplay_rng().draw_index(choices.len());
        let (_, _, kind) = choices.remove(i);
        apply(r, w, owner, kind);
    }
}

#[cfg(test)]
mod tests;

/// Meteor sites use a separate improvement and a single eligible subtype.
/// The two weighted draws still advance the shared gameplay stream.
pub(crate) fn meteor(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    plot: PlotId,
    owner: PlayerId,
    unit: Option<Unit>,
) -> bool {
    let s = w.state();
    let Some(p) = s
        .players()
        .get(owner)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return false;
    };
    let Some(table) = r.villages.as_ref().filter(|_| r.content.maya_gran_colombia) else {
        return false;
    };
    let city = match unit {
        Some(u) => (!p.cities.is_empty()).then(|| nearest(s, &u)),
        None => s.board().city_owner(plot),
    };
    let human = p.human_difficulty.is_some();
    let category = Category::Meteor;
    let weight = category.weight(p.village_history.count(category), r.content);
    w.gameplay_rng().draw_index(weight as usize);
    w.gameplay_rng().draw_index(100);
    w.player_mut(owner)
        .unwrap()
        .village_history_mut()
        .record(category);
    // The granted unit can itself land on this plot during placement.
    // Consume before the creation callback to prevent a second draw.
    w.take_goody(plot);
    if let Some(id) = city {
        construction::grant_meteor_unit(r, w, id);
    }
    if let Some(u) = unit
        && human
    {
        experience::recon(r, w, u.id, table.recon_experience);
        w.check_promotion_notification(u.id);
    }
    w.report_meteor_claimed(owner, plot);
    true
}
