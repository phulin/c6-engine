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

pub(super) fn damage(w: &mut WorldMut<'_>, id: UnitId, hits: i16) {
    if hits == 0 {
        return;
    }
    if w.state().units().get(id).is_some_and(|u| u.hp <= hits) {
        crate::lifecycle::destroy_unit(w, id);
    } else {
        w.damage_unit(id, hits);
    }
}

fn buildings(w: &mut WorldMut<'_>, city: CityId, plot: PlotId) {
    let c = w.state().cities().get(city).unwrap();
    let mut buildings: Vec<_> = c
        .building_plots
        .iter()
        .filter(|&&(kind, p)| p == plot && c.has_building(kind))
        .map(|&(kind, _)| kind)
        .collect();
    buildings.sort_unstable_by_key(|&kind| w.rules().building(kind).collection_index);
    // Each RemoveBuilding and RemoveProject promotes its successor
    // immediately. In particular a new front may claim a site or reserve
    // resources before the center clears the rest of the queue.
    for k in buildings {
        crate::progression::government::pillage_building(w, city, k);
        w.record_city_building_pillage(city, k);
        erase(w, city, |item| {
            matches!(item,
            ProductionItem::RepairBuilding(kind) | ProductionItem::Building(kind) if kind == k)
        });
    }
}

fn district(w: &mut WorldMut<'_>, id: DistrictId) {
    let rules = w.rules();
    let d = *w.state().districts().get(id).unwrap();
    let (city, kind) = (d.city, d.kind);
    if d.completed {
        let capacity = w.state().cities().get(city).unwrap().outer_max_hp;
        w.pillage_district_from_blast(id, capacity);
        economy::site_supply_changed(w, d.plot);
        for project in rules.available_projects() {
            if project.district == kind {
                erase(w, city, |item| {
                    item == ProductionItem::Project(project.kind)
                });
            }
        }
        if rules.district(kind).role == DistrictRole::Center {
            economy::stockpile::remove_front(w, city);
            let orders = w.destroy_city_from_blast(city);
            for order in orders {
                economy::queue::suspend(w, city, order);
            }
        }
    }
    // Removal addresses the district type. For repeatable sites the
    // first instance and the interrupted zoning plot can both differ
    // from the blast location.
    if economy::district_loss::remove_orders(w, d) {
        economy::queue::activate_front(w, city);
    }
}

fn erase(w: &mut WorldMut<'_>, city: CityId, matches: impl Fn(ProductionItem) -> bool) {
    let c = w.state().cities().get(city).unwrap();
    if !c.queue.iter().chain(&c.suspended).any(|o| matches(o.item)) {
        return;
    }
    if c.active_order().is_some_and(|o| matches(o.item)) {
        economy::stockpile::remove_front(w, city);
    }
    if economy::queue::retain_orders(w, city, |o| !matches(o.item)) {
        economy::queue::activate_front(w, city);
    }
}

enum Casualty {
    Unit(UnitId),
    Spy(PlayerId, usize),
}

pub(super) fn detonate(w: &mut WorldMut<'_>, actor: PlayerId, strike: Strike) {
    let rules = w.rules();
    let s = w.state();
    let plots: Vec<_> = s
        .board()
        .geometry()
        .in_radius(strike.target, strike.device.radius())
        .map(|(p, _)| p)
        .collect();
    let mut targets = Vec::new();
    let mut saved = Vec::new();
    let mut population: Vec<(CityId, u16)> = Vec::new();
    let mut city_hits = 0;
    let mut victims = BitMask64::EMPTY;
    for p in plots {
        let s = w.state();
        if let Some(owner) = s.board().owner(p) {
            victims.insert(owner.index());
            if owner != actor && !s.same_team(actor, owner) && s.city_at_plot(p).is_some() {
                city_hits += 1;
            }
        }
        // A previous plot's pillage can already have reassigned this worker.
        if let Some(id) = s.board().city_owner(p)
            && let Some(c) = s.cities().get(id)
            && c.worked_plots.contains(&p)
            && economy::citizens::can_work(s, c, p)
        {
            let workers = c.worked_plots.iter().filter(|&&plot| plot == p).count() as u16;
            if let Some((_, count)) = population.iter_mut().find(|(city, _)| *city == id) {
                *count += workers;
            } else {
                population.push((id, workers));
            }
        }
        if let Some(city) = s
            .board()
            .city_owner(p)
            .filter(|&city| s.cities().get(city).is_some())
        {
            buildings(w, city, p);
        }
        // AffectBuildings runs before the internal district exclusion.
        // An unfinished wonder has no building at this location.
        if let Some(kind) = w.state().board().wonder(p)
            && let Some(city) = w.state().wonder_city(kind)
        {
            if let Some(q) = w.state().board().wonder_repair_plot(kind) {
                economy::wonder_construction::resolve_site(w, q);
            }
            economy::wonders::set_damage(w, p, true);
            erase(
                w,
                city,
                |item| matches!(item, ProductionItem::Wonder {kind: k, ..} if k == kind),
            );
        }
        if let Some(id) = w.state().board().district(p)
            && w.state().board().wonder_site(p).is_none()
        {
            district(w, id);
        }
        if w.state().board().improvement(p).is_some() {
            w.damage_improvement(p);
        }
        if w.board().route(p) != c6_core::RouteTier::None {
            w.set_route_pillaged(p, true);
        }
        w.set_fallout(p, strike.device.duration().max(w.state().fallout(p)));

        // Native layer order is primary, trade, espionage, religious.
        let s = w.state();
        let start = targets.len();
        targets.extend(s.units_at(p).map(Casualty::Unit));
        for (owner, player) in s.players().iter() {
            for (i, spy) in player.espionage.spies.iter().enumerate() {
                let Some(post) = spy.as_ref().and_then(|spy| spy.station) else {
                    continue;
                };
                if crate::espionage::post_plot(s, post) != Some(p) {
                    continue;
                }
                if (owner == actor || s.diplomacy().get(owner, actor).alliance)
                    && !player.capital.is_none()
                {
                    saved.push((owner, i, player.capital));
                } else {
                    targets.push(Casualty::Spy(owner, i));
                }
            }
        }
        targets[start..].sort_by_key(|target| match *target {
            Casualty::Unit(id) => (
                rules.unit(s.units().get(id).unwrap().kind).layer_mask(),
                s.arrival_order(id),
            ),
            Casualty::Spy(owner, i) => (
                c6_rules::UnitDef::SPY,
                s.players().get(owner).unwrap().espionage.spies[i]
                    .unwrap()
                    .arrival,
            ),
        });
    }
    if city_hits > 0 {
        w.add_nuclear_city_hits(actor, city_hits);
    }
    for (id, count) in population {
        // ChangePopulation rejects an adjustment that would leave zero citizens.
        if count > 0
            && w.state()
                .cities()
                .get(id)
                .is_some_and(|c| c.population > count)
        {
            crate::progression::religion::benefits::change_population(
                w,
                id,
                w.cities().get(id).unwrap().population - count,
            );
        }
        economy::reassign_citizens(w, id);
    }
    for target in targets {
        let id = match target {
            Casualty::Unit(id) => id,
            Casualty::Spy(owner, i) => {
                w.remove_spy(owner, i);
                continue;
            }
        };
        let Some(u) = w.state().units().get(id) else {
            continue;
        };
        let def = rules.unit(u.kind);
        if def.is_combat() {
            victims.insert(u.owner.index());
        }
        damage(w, id, hits(100, def.blast_resistance));
    }
    for (owner, i, city) in saved {
        w.set_spy_escape(owner, i, None);
        w.set_spy_station(
            owner,
            i,
            Some(Station {
                city,
                owner,
                assignment: Some(Assignment {
                    mission: Mission::Travel,
                    completes: w.state().turn() + 1,
                    siphon: 0,
                }),
            }),
        );
    }
    w.record_detonation(actor);
    diplomacy::congress::emergency::hostile::nuclear(w, actor);
    for i in victims.iter_ones() {
        let owner = PlayerId::new(i as u32);
        if diplomacy::can_declare_war_with_cause(
            w.state(),
            actor,
            owner,
            crate::state::diplomacy::WarCause::Surprise,
        ) {
            diplomacy::war::declare_with_cause(
                w,
                actor,
                owner,
                crate::state::diplomacy::WarCause::Surprise,
            );
        }
    }
}
