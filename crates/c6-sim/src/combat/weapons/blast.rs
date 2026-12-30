use super::*;
use crate::state::{
    ProductionItem,
    espionage::{Assignment, Mission, Station},
};
use crate::{combat::strength, economy};
use c6_core::{BitMask64, CityId, DistrictId};
use c6_rules::DistrictRole;

pub(super) fn hits(base: i32, resistance: u8) -> i16 {
    let reduction = base * strength::damage_fraction_q8(i32::from(resistance)) / 256;
    (base - reduction).max(0) as i16
}

pub(super) fn damage(rules: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, hits: i16) {
    if hits == 0 {
        return;
    }
    if w.state().units().get(id).is_some_and(|u| u.hp <= hits) {
        crate::lifecycle::destroy_unit(rules, w, id);
    } else {
        w.edit_unit(id, |u| u.hp -= hits);
    }
}

fn district(rules: &CompiledRules, w: &mut WorldMut<'_>, id: DistrictId) {
    let s = w.state();
    let d = *s.districts().get(id).unwrap();
    let (city, kind, complete) = (d.city, d.kind, d.completed);
    let c = s.cities().get(city).unwrap();
    let capacity = c.outer_max_hp;
    let def = rules.district(kind);
    let here = |k| k == kind || def.replaces == Some(k);
    let center = def.role == DistrictRole::Center;
    let buildings: Vec<_> = c
        .buildings
        .iter_ones()
        .map(|i| &rules.buildings[i])
        .filter(|b| here(b.district) && c.building_plot(b.kind).is_none_or(|p| p == d.plot))
        .map(|b| b.kind)
        .collect();
    // Each RemoveBuilding and RemoveProject promotes its successor
    // immediately. In particular a new front may claim a site or reserve
    // resources before the center clears the rest of the queue.
    for k in buildings {
        crate::progression::government::pillage_building(rules, w, city, k);
        w.edit_city(city, |c| {
            c.full_cost_repairs.insert(k.index());
            c.repair_plots.retain(|&(kind, _)| kind != k);
            if c.barrier_repair_credit.is_some_and(|(kind, _)| kind == k) {
                c.barrier_repair_credit = None;
            }
        });
        erase(rules, w, city, |item| {
            matches!(item,
            ProductionItem::RepairBuilding(kind) | ProductionItem::Building(kind) if kind == k)
        });
    }
    if complete {
        w.edit_district_with_rules(rules, id, |d| {
            d.pillaged = true;
            d.hp = 0;
            d.outer_hp = 0;
            if d.max_hp > 0 {
                d.outer_max_hp = capacity;
            }
        });
        economy::site_supply_changed(rules, w, d.plot);
        for project in &rules.projects {
            if project.district == kind {
                erase(rules, w, city, |item| {
                    item == ProductionItem::Project(project.kind)
                });
            }
        }
        if center {
            economy::stockpile::remove_front(rules, w, city);
            let mut orders = Vec::new();
            w.edit_city(city, |c| {
                c.hp = 0;
                c.outer_hp = 0;
                orders = std::mem::take(&mut c.queue);
            });
            for order in orders {
                economy::queue::suspend(w, city, order);
            }
        }
    }
    // Removal addresses the district type. For repeatable sites the
    // first instance and the interrupted zoning plot can both differ
    // from the blast location.
    if economy::district_loss::remove_orders(rules, w, d) {
        economy::queue::activate_front(rules, w, city);
    }
}

fn erase(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    matches: impl Fn(ProductionItem) -> bool,
) {
    let c = w.state().cities().get(city).unwrap();
    if !c.queue.iter().chain(&c.suspended).any(|o| matches(o.item)) {
        return;
    }
    if c.active_order().is_some_and(|o| matches(o.item)) {
        economy::stockpile::remove_front(rules, w, city);
    }
    if economy::queue::retain_orders(w, city, |o| !matches(o.item)) {
        economy::queue::activate_front(rules, w, city);
    }
}

fn spies(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, plots: &[PlotId]) {
    let s = w.state();
    let mut changes = Vec::new();
    for (id, p) in s.players().iter() {
        for (i, entry) in p.espionage.spies.iter().enumerate() {
            let Some(mut spy) = *entry else { continue };
            let Some(post) = spy.station else { continue };
            if !crate::espionage::post_plot(rules, s, post)
                .is_some_and(|plot| plots.contains(&plot))
            {
                continue;
            }
            let saved =
                (id == actor || s.diplomacy().get(id, actor).alliance) && !p.capital.is_none();
            spy.escape = None;
            spy.station = Some(Station {
                city: p.capital,
                owner: id,
                assignment: Some(Assignment {
                    mission: Mission::Travel,
                    completes: s.turn() + 1,
                    siphon: 0,
                }),
            });
            changes.push((id, i, saved.then_some(spy)));
        }
    }
    for (owner, i, spy) in changes {
        w.edit_spies(owner, |roster| roster[i] = spy);
    }
}

pub(super) fn detonate(
    rules: &CompiledRules,
    ids: c6_rules::StockIds,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    strike: Strike,
    events: &mut Vec<crate::GameEvent>,
) {
    let s = w.state();
    let plots: Vec<_> = s
        .board()
        .geometry()
        .in_radius(strike.target, strike.device.radius())
        .map(|(p, _)| p)
        .collect();
    // Capture assignments before pillage or contamination can move workers.
    let mut population: Vec<(CityId, u16)> = Vec::new();
    let mut city_hits = 0;
    let mut victims = BitMask64::EMPTY;
    for &p in &plots {
        if let Some(owner) = s.board().owner(p) {
            victims.insert(owner.index());
            if owner != actor && !s.same_team(actor, owner) && s.city_at_plot(p).is_some() {
                city_hits += 1;
            }
        }
        if let Some(id) = s.board().city_owner(p)
            && !population.iter().any(|&(city, _)| city == id)
            && let Some(c) = s.cities().get(id)
        {
            let count = c
                .worked_plots
                .iter()
                .filter(|&&p| plots.contains(&p) && economy::citizens::can_work(rules, s, c, p))
                .count();
            population.push((id, count as u16));
        }
    }
    if city_hits > 0 {
        w.edit_arsenal(actor, |a| a.city_hits += city_hits);
    }
    for &p in &plots {
        // AffectBuildings runs before the internal district exclusion.
        // An unfinished wonder has no building at this location.
        if let Some(kind) = w.state().board().wonder(p)
            && let Some(city) = w.state().wonder_city(kind)
        {
            if let Some(q) = w.state().board().wonder_repair_plot(kind) {
                economy::wonder_construction::resolve_site(rules, w, q);
            }
            economy::wonders::set_damage(rules, w, p, true);
            erase(
                rules,
                w,
                city,
                |item| matches!(item, ProductionItem::Wonder {kind: k, ..} if k == kind),
            );
        }
        if let Some(id) = w.state().board().district(p)
            && w.state().board().wonder_site(p).is_none()
        {
            district(rules, w, id);
        }
        if w.state().board().improvement(p).is_some() {
            w.damage_improvement_with_rules(rules, p);
        }
        w.set_route_pillaged(p, true);
        w.set_fallout(p, strike.device.duration().max(w.state().fallout(p)));
    }
    for (id, count) in population {
        // ChangePopulation rejects an adjustment that would leave zero citizens.
        if count > 0
            && w.state()
                .cities()
                .get(id)
                .is_some_and(|c| c.population > count)
        {
            crate::progression::religion::benefits::change(rules, w, id, |c| c.population -= count);
        }
        economy::reassign_citizens(rules, w, id);
    }
    let targets: Vec<_> = w
        .state()
        .units()
        .iter()
        .filter(|(_, u)| plots.contains(&air::position(rules, w.state(), u)))
        .map(|(id, _)| id)
        .collect();
    for id in targets {
        let Some(u) = w.state().units().get(id) else {
            continue;
        };
        let def = rules.unit(u.kind);
        if def.is_combat() {
            victims.insert(u.owner.index());
        }
        damage(rules, w, id, hits(100, def.blast_resistance));
    }
    spies(rules, w, actor, &plots);
    w.record_detonation(actor);
    diplomacy::congress::emergency::hostile::nuclear(w, actor);
    for i in victims.iter_ones() {
        let owner = PlayerId::new(i as u32);
        if diplomacy::can_declare_war_with_cause(
            rules,
            ids,
            w.state(),
            actor,
            owner,
            crate::state::diplomacy::WarCause::Surprise,
        ) {
            diplomacy::war::declare_with_cause(
                rules,
                ids,
                w,
                actor,
                owner,
                crate::state::diplomacy::WarCause::Surprise,
                events,
            );
        }
    }
}
