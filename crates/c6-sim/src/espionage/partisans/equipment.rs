//! UnitProduction::GetBestUnitWith uses the target's military intelligence.
//! Selection is deterministic. There is no cost divisor in the final score.
use crate::state::{GameState, Player};
use crate::{combat::efficiency, economy::stockpile};
#[cfg(test)]
use c6_core::ResourceKind;
use c6_core::UnitKind;
use c6_rules::{CompiledRules, UnitDef, barbarians::RecruitTag};

const ONE: i64 = 256;

#[derive(Default, Clone, Copy)]
struct Score {
    own: i64,
    enemy: i64,
    all: i64,
}

fn score(rules: &CompiledRules, state: &GameState, p: &Player, unit: &UnitDef) -> Score {
    let mut sums = Score::default();
    let mut counts = Score::default();
    for report in p.espionage.armies() {
        let known = rules.unit(report.kind);
        if known.melee == 0
            || known.flags.explorer
            || p.unit_obsolete(known)
            || !state
                .players()
                .get(report.owner)
                .is_some_and(|who| who.alive)
        {
            continue;
        }
        let cost = efficiency::against(known, unit);
        counts.all += 1;
        sums.all += cost;
        if state.is_at_war(p.id, report.owner) {
            counts.enemy += 1;
            sums.enemy += cost;
        }
        if p.id == report.owner {
            counts.own += 1;
            sums.own += cost;
        }
    }
    let mut result = if counts.all == 0 {
        Score {
            own: ONE,
            enemy: ONE,
            all: ONE,
        }
    } else if sums.all > 0 {
        Score {
            own: counts.own * ONE * ONE / sums.own.max(ONE),
            enemy: if sums.enemy > 0 {
                counts.enemy * ONE * ONE / sums.enemy
            } else {
                0
            },
            all: counts.all * ONE * ONE / sums.all,
        }
    } else {
        sums
    };
    if unit.flags.unique {
        result.enemy = result.enemy * 5 / 4;
        result.all = result.all * 5 / 4;
    }
    result
}

fn eligible(rules: &CompiledRules, p: &Player, u: &UnitDef) -> bool {
    if !p.has_unit_prerequisites(u)
        || p.unit_obsolete(u)
        || u.flags.unique && !p.unique_units.contains(u.kind.index())
        || rules
            .leader(p.leader)
            .is_some_and(|l| l.unit(u.kind) != u.kind)
    {
        return false;
    }
    if let Some(resource) = u.prereq_resource {
        if stockpile::available(p, resource) <= 0 {
            return false;
        }
        // GetBestUnitWith requires a strictly positive balance from the
        // target's last activation, independently of its current stock.
        if u.resource_upkeep > 0 && p.resource_rate(resource).net() <= 0 {
            return false;
        }
    }
    true
}

pub(super) fn choose(
    rules: &CompiledRules,
    state: &GameState,
    p: &Player,
    tag: RecruitTag,
) -> Option<UnitKind> {
    let mut ranked: Vec<_> = rules
        .units
        .iter()
        .filter(|u| u.rebel_role == Some(tag) && eligible(rules, p, u))
        .map(|u| (u, score(rules, state, p, u)))
        .collect();
    // The rebellion passes the host as the opponent. Prefer counters to
    // its own army first, then compare wartime and overall efficiency.
    ranked.sort_unstable_by_key(|(u, s)| {
        (
            std::cmp::Reverse((s.own, s.enemy, s.all, u.melee.max(u.ranged))),
            u.collection_index,
        )
    });
    let mut best = None;
    let mut minimum = (-1, -1);
    for (u, s) in ranked {
        if s.enemy > minimum.0 && s.all > minimum.1 {
            minimum = (s.enemy, s.all);
            best = Some(u.kind);
        }
    }
    best
}

#[test]
fn partisan_artillery_requires_sampled_surplus_and_available_stock() {
    use crate::state::{Board, PlayerKind};
    use crate::{economy, lifecycle, world};
    use c6_core::{PlayerId, PlotId, UnitId};
    use c6_rules::{Terrain, stock_rules};
    let r = stock_rules();
    let board = Board::new(12, 10, true, Terrain::Grassland);
    let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        120,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ));
    lifecycle::apply_found_city(&mut w, a, UnitId::NONE, PlotId::new(50), String::new());
    let well = PlotId::new(51);
    w.set_resource(well, ResourceKind::Oil);
    w.set_improvement(well, r.resource(ResourceKind::Oil).improvement);
    let gun = r.units.iter().find(|u| u.key == "artillery").unwrap();
    let tank = r.units.iter().find(|u| u.key == "tank").unwrap().kind;
    w.edit_player(a, |p| {
        p.setup_facts()
            .techs
            .insert(gun.prereq_tech.unwrap().index());
        p.setup_facts()
            .techs
            .insert(r.resource(ResourceKind::Oil).reveal_tech.unwrap().index());
    });
    let chosen = |s: &GameState| choose(r, s, s.players().get(a).unwrap(), RecruitTag::Ranged);
    let rate = |s: &GameState| s.players().get(a).unwrap().resource_rate(ResourceKind::Oil);
    for q in [52, 53, 54] {
        let unit = world::spawn_unit(&mut w, a, tank, PlotId::new(q), None);
        if q == 54 {
            w.edit_unit_grants(unit, |g| g.ignore_resource_maintenance = true);
        }
    }
    stockpile::collect(&mut w, a);
    economy::power::military_upkeep(&mut w, a);
    assert_eq!(rate(w.state()).net(), 1);
    assert_eq!(chosen(w.state()), Some(gun.kind));
    // A reservation alters the stock test independently of the rate.
    w.edit_player(a, |player| {
        player.change_reserved_resource(ResourceKind::Oil, 1)
    });
    assert_ne!(chosen(w.state()), Some(gun.kind));
    w.edit_player(a, |player| {
        player.change_reserved_resource(ResourceKind::Oil, -1)
    });
    world::spawn_unit(&mut w, a, tank, PlotId::new(55), None);
    w.set_improvement_pillaged(well, true);
    assert_eq!(chosen(w.state()), Some(gun.kind));
    w.set_improvement_pillaged(well, false);
    stockpile::collect(&mut w, a);
    economy::power::military_upkeep(&mut w, a);
    assert_eq!(rate(w.state()).net(), 0);
    assert_ne!(chosen(w.state()), Some(gun.kind));
    w.set_improvement_pillaged(well, true);
    stockpile::collect(&mut w, a);
    economy::power::military_upkeep(&mut w, a);
    assert_eq!(rate(w.state()).net(), -3);
    assert_eq!(
        w.state()
            .players()
            .get(a)
            .unwrap()
            .strategic_amount(ResourceKind::Oil),
        0
    );
    // Receiving stock after upkeep cannot undo a negative sampled rate.
    w.edit_player(a, |player| {
        player.strategic_stock[ResourceKind::Oil.index()] = 10
    });
    assert_ne!(chosen(w.state()), Some(gun.kind));
}
