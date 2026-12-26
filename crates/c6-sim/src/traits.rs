//! One-shot trait hooks. Recurring effects use the shared modifier evaluator.
use c6_core::{CityId, PlayerId, UnitId};
use c6_rules::{CompiledRules, Grant, StockIds, Unlock};
use c6_state::WorldMut;

pub fn initialize(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    def: &c6_rules::LeaderDef,
) {
    let p = w.player_mut(owner).unwrap();
    p.leader = Some(def.leader);
    for &u in &def.unlocks {
        match u {
            Unlock::Unit(k, _) => {
                p.unique_units.insert(k.index());
            }
            Unlock::Building(k, _) => {
                p.unique_buildings.insert(k.index());
            }
            Unlock::District(k, _) => {
                p.unique_districts.insert(k.index());
            }
        }
    }
    for &grant in &def.events {
        match grant {
            Grant::StartTech(k) => {
                w.player_mut(owner).unwrap().techs.insert(k.index());
                w.mark_research_changed(owner);
            }
            Grant::StartBoost(k) => {
                crate::progression::boost_tech(rules, w, owner, k);
            }
            _ => {}
        }
    }
}

pub fn found(
    rules: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
    first: bool,
) {
    let Some(def) = rules.leader(w.state().players().get(owner).and_then(|p| p.leader)) else {
        return;
    };
    for &grant in &def.events {
        match grant {
            Grant::FoundBuilding(b) => w.add_city_building(city, b),
            Grant::CapitalPopulation(n) if first => w.edit_city(city, |c| c.population += n),
            Grant::CapitalBuilder if first => {
                let runtime = crate::SimRuntime::rebuild(w.state());
                crate::economy::construction::grant_unit(rules, w, &runtime, city, ids.builder);
            }
            _ => {}
        }
    }
}

pub fn kill(rules: &CompiledRules, w: &mut WorldMut<'_>, winner: UnitId, loser: UnitId) {
    crate::progression::religion::benefits::on_kill(rules, w, winner, loser);
    let owner = w.state().units().get(winner).unwrap().owner;
    let Some(def) = rules.leader(w.state().players().get(owner).and_then(|p| p.leader)) else {
        return;
    };
    let victim = rules.unit(w.state().units().get(loser).unwrap().kind);
    if !victim.is_combat() {
        return;
    }
    for &grant in &def.events {
        match grant {
            Grant::HealOnKill(amount) => w.edit_unit(winner, |u| {
                u.hp = (u.hp + amount).min(c6_state::Unit::MAX_HP)
            }),
            Grant::KillCulturePercent(percent) => {
                crate::progression::credit_culture(
                    rules,
                    w,
                    owner,
                    percent * i32::from(victim.melee),
                );
            }
            _ => {}
        }
    }
}
