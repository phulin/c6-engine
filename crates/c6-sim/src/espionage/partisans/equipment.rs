//! UnitProduction::GetBestUnitWith uses the target's military intelligence.
//! Selection is deterministic. There is no cost divisor in the final score.
use crate::state::espionage::PartisanEquipment;
use crate::state::{GameState, Player};
use crate::{combat::efficiency, economy::stockpile};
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

fn score(p: &Player, unit: &UnitDef, sums: Score, counts: Score) -> Score {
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
    if let Some(resource) = unit.ai_maintenance() {
        let rate = p.resource_rate(resource);
        let divisor = i64::from((1 + rate.units - rate.extracted).max(1));
        result.all /= divisor;
        result.enemy /= divisor;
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
    u.prereq_resource
        .is_none_or(|resource| stockpile::available(p, resource) > 0)
}

impl PartisanEquipment {
    pub(super) fn anti_cavalry_for(self, p: &Player) -> Option<UnitKind> {
        let oil = usize::from(p.resource_rate(ResourceKind::Oil).net() > 0);
        let coal = usize::from(p.resource_rate(ResourceKind::Coal).net() > 0);
        self.anti_cavalry[oil | coal << 1]
    }

    pub(super) fn ranged_for(self, p: &Player) -> Option<UnitKind> {
        let oil = usize::from(p.resource_rate(ResourceKind::Oil).net() > 0);
        let aluminum = usize::from(p.resource_rate(ResourceKind::Aluminum).net() > 0);
        self.ranged[oil | aluminum << 1]
    }
}

pub(crate) fn partisan_equipment(state: &GameState, p: &Player) -> PartisanEquipment {
    let rules = state.rules();
    // Every candidate sees the same army. Neutral efficiency depends
    // only on the two definitions, so count identical opponents together.
    let mut counts = Score::default();
    let mut by_kind = vec![Score::default(); rules.units.len()];
    let mut kinds = Vec::new();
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
        let n = &mut by_kind[report.kind.index()];
        if n.all == 0 {
            kinds.push(known);
        }
        let enemy = i64::from(state.is_at_war(p.id, report.owner));
        let own = i64::from(p.id == report.owner);
        for total in [n, &mut counts] {
            total.all += 1;
            total.enemy += enemy;
            total.own += own;
        }
    }
    let mut ranked: Vec<_> = rules
        .units
        .iter()
        .filter(|u| u.rebel_role.is_some() && eligible(rules, p, u))
        .map(|u| {
            let mut sums = Score::default();
            for known in &kinds {
                let cost = efficiency::against(known, u);
                let n = by_kind[known.kind.index()];
                sums.all += cost * n.all;
                sums.enemy += cost * n.enemy;
                sums.own += cost * n.own;
            }
            (u, score(p, u, sums, counts))
        })
        .collect();
    // The rebellion passes the host as the opponent. Prefer counters to
    // its own army first, then compare wartime and overall efficiency.
    ranked.sort_unstable_by_key(|(u, s)| {
        (
            std::cmp::Reverse((s.own, s.enemy, s.all, u.melee.max(u.ranged))),
            u.collection_index,
        )
    });
    let choose = |tag, supply: usize| {
        let mut best = None;
        let mut minimum = (-1, -1);
        for &(u, s) in &ranked {
            if u.rebel_role == Some(tag)
                && match u.ai_maintenance() {
                    Some(ResourceKind::Oil) => supply & 1 != 0,
                    Some(ResourceKind::Coal | ResourceKind::Aluminum) => supply & 2 != 0,
                    Some(_) => false,
                    None => true,
                }
                && s.enemy > minimum.0
                && s.all > minimum.1
            {
                minimum = (s.enemy, s.all);
                best = Some(u.kind);
            }
        }
        best
    };
    PartisanEquipment {
        anti_cavalry: std::array::from_fn(|i| choose(RecruitTag::AntiCavalry, i)),
        ranged: std::array::from_fn(|i| choose(RecruitTag::Ranged, i)),
    }
}

#[test]
fn partisans_check_actual_stock_but_use_the_ai_table_for_maintenance() {
    use crate::state::{Board, PlayerKind};
    use crate::{economy, lifecycle, world};
    use c6_core::{PlotId, UnitId};
    use c6_rules::{Terrain, stock_rules};
    let r = stock_rules();
    let board = Board::new(12, 10, true, Terrain::Grassland);
    let mut s = GameState::new(
        board,
        crate::GameSettings {
            content: r.content,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = w.add_player(
        String::new(),
        PlayerKind::Major,
        c6_core::GovernmentKind::Chiefdom,
    );
    lifecycle::apply_found_city(&mut w, a, UnitId::NONE, PlotId::new(50), String::new());
    let well = PlotId::new(51);
    w.set_resource(well, ResourceKind::Oil);
    w.set_improvement(well, r.resource(ResourceKind::Oil).improvement);
    let gun = r.units.iter().find(|u| u.key == "artillery").unwrap();
    assert_eq!(gun.ai_maintenance(), None);
    assert_eq!(
        r.unit(UnitKind::AtCrew).ai_maintenance(),
        Some(ResourceKind::Coal)
    );
    assert_eq!(
        r.unit(UnitKind::FieldCannon).ai_maintenance(),
        Some(ResourceKind::Oil)
    );
    let tank = r.units.iter().find(|u| u.key == "tank").unwrap().kind;
    w.grant_tech(a, gun.prereq_tech.unwrap());
    w.grant_tech(a, r.resource(ResourceKind::Oil).reveal_tech.unwrap());
    let chosen = |s: &GameState| {
        let p = s.players().get(a).unwrap();
        p.espionage.partisans.ranged_for(p)
    };
    let rate = |s: &GameState| s.players().get(a).unwrap().resource_rate(ResourceKind::Oil);
    for q in [52, 53, 54] {
        let unit = world::spawn_unit(&mut w, a, tank, PlotId::new(q), None);
        if q == 54 {
            w.set_unit_ignore_resource_maintenance(unit, true);
        }
    }
    stockpile::collect(&mut w, a);
    economy::power::military_upkeep(&mut w, a);
    w.assess_partisans(a);
    assert_eq!(rate(w.state()).net(), 1);
    assert_eq!(chosen(w.state()), Some(gun.kind));
    // A reservation only affects the next assessment. Upkeep is checked live.
    w.change_reserved_resource(a, ResourceKind::Oil, 1);
    assert_eq!(chosen(w.state()), Some(gun.kind));
    w.assess_partisans(a);
    assert_ne!(chosen(w.state()), Some(gun.kind));
    w.change_reserved_resource(a, ResourceKind::Oil, -1);
    w.assess_partisans(a);
    world::spawn_unit(&mut w, a, tank, PlotId::new(55), None);
    w.set_improvement_pillaged(well, true);
    assert_eq!(chosen(w.state()), Some(gun.kind));
    w.set_improvement_pillaged(well, false);
    stockpile::collect(&mut w, a);
    economy::power::military_upkeep(&mut w, a);
    assert_eq!(rate(w.state()).net(), 0);
    assert_eq!(chosen(w.state()), Some(gun.kind));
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
    // Artillery has real oil upkeep but no corresponding AI upkeep row.
    w.set_strategic_stock(a, ResourceKind::Oil, 10);
    assert_eq!(chosen(w.state()), Some(gun.kind));
}
