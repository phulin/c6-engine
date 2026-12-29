//! Start, settlement and combat triggers use the same active sources and
//! predicates as continuous modifiers. Only the effect application writes state.
use crate::modifiers::{self, EvalContext};
use c6_core::{CityId, EntityId, PlayerId, PlotId, TechKind, UnitId};
use c6_rules::{CompiledRules, Grant, RewardYield, UnitTrigger, Unlock};
use c6_rules::{ModifierHook, ModifierOp};
use c6_state::WorldMut;

pub fn initialize(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    def: &c6_rules::LeaderDef,
) {
    let mut p = w.player_mut(owner).unwrap();
    p.set_leader(Some(def.leader));
    for &u in &def.unlocks {
        match u {
            Unlock::Unit(k, _) => {
                p.unique_units_mut().insert(k.index());
            }
            Unlock::Building(k, _) => {
                p.unique_buildings_mut().insert(k.index());
            }
            Unlock::District(k, _) => {
                p.unique_districts_mut().insert(k.index());
            }
        }
    }
    apply(rules, w, EvalContext::for_player(owner), Event::Start);
}

/// OnDistrictConstructed counts currently owned completions, even pillaged
/// ones. Losing the last district of a type can make it a first again.
pub(crate) fn first_district(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &crate::SimRuntime,
    owner: PlayerId,
    city: CityId,
    kind: c6_core::DistrictKind,
) {
    use c6_rules::{DistrictRole, RuleFlag};
    let s = w.state();
    let def = r.district(kind);
    if def.role == DistrictRole::Center
        || !modifiers::has_flag(
            r,
            s,
            RuleFlag::FirstDistrictReward,
            &EvalContext::for_player(owner),
        )
    {
        return;
    }
    let base = def.replaces.unwrap_or(kind);
    if s.districts()
        .iter()
        .filter(|(_, d)| {
            d.completed
                && r.district(d.kind).replaces.unwrap_or(d.kind) == base
                && s.cities().get(d.city).is_some_and(|c| c.owner == owner)
        })
        .nth(1)
        .is_some()
    {
        return;
    }
    if !def.specialty || def.role == DistrictRole::Government {
        if let Some(mut p) = w.player_mut(owner) {
            p.set_envoys_available(p.envoys_available.saturating_add(1));
        }
        return;
    }
    let p = s.players().get(owner).unwrap();
    let leader = r.leader(p.leader);
    // XP2 tests civilization availability, not ordinary research or queue
    // prerequisites. The building collection order breaks equal-cost ties.
    let mut rows: Vec<_> = r.buildings.iter().filter(|b| b.district == kind).collect();
    rows.sort_unstable_by_key(|b| b.collection_index);
    let mut best = None;
    let mut minimum = i32::MAX;
    for b in rows {
        if b.cost >= minimum {
            continue;
        }
        minimum = b.cost;
        if (!b.unique || p.unique_buildings.contains(b.kind.index()))
            && leader.is_none_or(|l| l.building(b.kind) == b.kind)
        {
            best = Some(b.kind);
        }
    }
    if let Some(k) = best {
        crate::economy::complete_item(r, w, rt, city, c6_state::ProductionItem::Building(k));
    }
}

pub fn found(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
    first: bool,
) {
    apply(
        rules,
        w,
        EvalContext::for_city(owner, city),
        Event::Found(city, first),
    );
}

pub(crate) fn acquired(rules: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId, city: CityId) {
    apply(
        rules,
        w,
        EvalContext::for_city(owner, city),
        Event::Acquired(city),
    );
}

pub(crate) fn conquered(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
) {
    apply(
        rules,
        w,
        EvalContext::for_city(owner, city),
        Event::Conquered,
    );
}

pub(crate) fn route_started(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    origin: CityId,
    destination: CityId,
) {
    let mut ctx = EvalContext::for_city(owner, origin);
    ctx.plot = w.state().cities().get(destination).map(|c| c.plot);
    apply(rules, w, ctx, Event::Route(destination));
}

pub(crate) fn trader_moved(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    unit: UnitId,
    plot: PlotId,
) {
    apply(
        rules,
        w,
        EvalContext::for_unit(owner, unit, plot),
        Event::TraderMoved(plot),
    );
}

pub(crate) fn dedicated(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    d: c6_rules::Dedication,
) {
    apply(
        rules,
        w,
        EvalContext::for_player(owner),
        Event::Dedication(d),
    );
}

/// Future-era upgrades also apply to robots trained after research.
pub(crate) fn grant_researched_promotions(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    unit: UnitId,
) {
    let u = world.state().units().get(unit).unwrap();
    let def = rules.unit(u.kind);
    let owner = u.owner;
    if def.flags.ability_tags.matches(c6_rules::AbilityTags::ROBOT) {
        let known = world.state().players().get(owner).unwrap().techs;
        for tech in known.iter_ones() {
            if let Some(promo) = rules.techs[tech].grants_promotion {
                crate::progression::choices::grant(rules, world, unit, promo);
            }
        }
    }
}

pub(crate) fn researched(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    tech: TechKind,
) {
    if let Some(promo) = rules.tech(tech).grants_promotion {
        for id in w.state().players().get(owner).unwrap().units.clone() {
            if let Some(u) = w.state().units().get(id)
                && rules
                    .unit(u.kind)
                    .flags
                    .ability_tags
                    .matches(c6_rules::AbilityTags::ROBOT)
            {
                crate::progression::choices::grant(rules, w, id, promo);
            }
        }
    }
    if rules.tech(tech).urban_defenses > 0 {
        crate::economy::defenses::research(rules, w, owner);
    }
    apply(
        rules,
        w,
        EvalContext::for_player(owner),
        Event::Research(tech),
    );
}

pub fn kill(rules: &CompiledRules, w: &mut WorldMut<'_>, winner: UnitId, loser: UnitId) {
    let victor = w.state().units().get(winner).unwrap();
    let defeated = w.state().units().get(loser).unwrap();
    let victim = rules.unit(defeated.kind);
    if victim.is_combat() {
        apply(
            rules,
            w,
            EvalContext::for_unit(victor.owner, winner, defeated.plot),
            Event::Kill(
                winner,
                crate::combat::air::combat_base(rules, w.state(), defeated),
                crate::combat::unit_era(w.state(), victor.owner, rules.unit(victor.kind))
                    > crate::combat::unit_era(w.state(), defeated.owner, victim),
            ),
        );
    }
}

pub(crate) fn camp(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    plot: c6_core::PlotId,
    unit: Option<UnitId>,
) {
    let mut ctx = EvalContext::for_player(owner);
    ctx.plot = Some(plot);
    ctx.unit = unit;
    apply(rules, w, ctx, Event::Camp(unit));
}

pub(crate) fn foreign_settlement(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
    plot: PlotId,
) {
    apply(
        r,
        w,
        EvalContext::for_city(owner, city),
        Event::NewContinent(city, plot),
    );
}

pub(crate) fn golden_age(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId) {
    apply(r, w, EvalContext::for_player(owner), Event::GoldenAge);
}

pub(crate) fn district_completed(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
    kind: c6_core::DistrictKind,
    plot: PlotId,
) {
    let mut ctx = EvalContext::for_city(owner, city);
    ctx.plot = Some(plot);
    apply(r, w, ctx, Event::District(city, kind, plot));
}

#[derive(Clone, Copy)]
enum Event {
    GoldenAge,
    NewContinent(CityId, PlotId),
    District(CityId, c6_core::DistrictKind, PlotId),
    Conquered,
    Start,
    Acquired(CityId),
    Route(CityId),
    TraderMoved(PlotId),
    Research(TechKind),
    Dedication(c6_rules::Dedication),
    Found(CityId, bool),
    Kill(UnitId, i32, bool),
    Camp(Option<UnitId>),
}

fn apply(rules: &CompiledRules, w: &mut WorldMut<'_>, ctx: EvalContext, event: Event) {
    let owner = ctx.player;
    let leader = w.state().players().get(owner).and_then(|p| p.leader);
    let hook = match event {
        Event::NewContinent(..) => ModifierHook::NewContinentFounded,
        Event::GoldenAge => ModifierHook::GoldenAgeStarted,
        Event::District(..) => ModifierHook::DistrictCompleted,
        Event::Conquered => ModifierHook::CityConquered,
        Event::Start => ModifierHook::GameStart,
        Event::Acquired(_) => ModifierHook::CityAcquired,
        Event::Route(_) => ModifierHook::RouteStarted,
        Event::TraderMoved(_) => ModifierHook::TraderMoved,
        Event::Research(_) => ModifierHook::TechCompleted,
        Event::Dedication(_) => ModifierHook::DedicationSelected,
        Event::Found(..) => ModifierHook::CityFounded,
        Event::Kill(..) => ModifierHook::UnitDefeated,
        Event::Camp(..) => ModifierHook::CampCleared,
    };
    for m in rules.modifiers.triggered(leader, hook) {
        if !modifiers::active(rules, w.state(), &ctx, m) {
            continue;
        }
        let ModifierOp::Grant(grant) = m.def.op else {
            unreachable!()
        };
        match (event, grant) {
            (Event::GoldenAge, Grant::GoldenAgeTradeCapacity(n))
            | (Event::NewContinent(..), Grant::ForeignContinentTradeCapacity(n)) => {
                let mut p = w.player_mut(owner).unwrap();
                p.set_trade_capacity(p.trade_capacity.saturating_add(n));
            }
            (Event::NewContinent(city, plot), Grant::ForeignContinentUnit(class)) => {
                crate::economy::construction::grant_best_unit(rules, w, city, plot, |u| {
                    u.promotion_class == class
                });
            }
            (Event::District(city, kind, plot), Grant::DistrictNavalUnit(needed)) => {
                if needed == kind {
                    crate::economy::construction::grant_best_unit(rules, w, city, plot, |u| {
                        u.domain == c6_rules::Domain::Sea
                    });
                }
            }
            (Event::Conquered, Grant::CaptureEureka) => {
                crate::movement::villages::eurekas(rules, w, owner, 1)
            }
            (Event::Conquered, Grant::CaptureInspiration) => {
                crate::movement::villages::inspirations(rules, w, owner, 1)
            }
            (Event::Conquered, Grant::CaptureHeal(amount)) => {
                for id in w.state().players().get(owner).unwrap().units.clone() {
                    w.edit_unit(id, |u| {
                        u.hp = u.hp.saturating_add(amount).min(c6_state::Unit::MAX_HP)
                    });
                }
            }
            (Event::Start, Grant::StartTech(k)) => {
                let mut p = w.player_mut(owner).unwrap();
                p.insert_tech(k);
                p.set_district_discounts(None);
            }
            (Event::Dedication(d), Grant::DedicationBoost(required, era, tech)) => {
                if d == required && w.state().world_era() == era {
                    crate::progression::boost_tech(rules, w, owner, tech);
                }
            }
            (Event::Dedication(d), Grant::CapitalUnit(UnitTrigger::Dedication(required), kind)) => {
                if d == required
                    && let Some(capital) = w
                        .state()
                        .players()
                        .get(owner)
                        .and_then(|p| p.capital.into_option())
                {
                    crate::economy::construction::grant_exact_in_city(rules, w, capital, kind);
                }
            }
            (Event::Start, Grant::StartBoost(k)) => {
                crate::progression::boost_tech(rules, w, owner, k);
            }
            (Event::Route(city), Grant::TradingPost(_)) => {
                crate::economy::trade::route_post(rules, w, owner, city, true);
            }
            (Event::Acquired(city), Grant::TradingPost(_)) => {
                crate::economy::trade::establish_post(rules, w, owner, city);
            }
            (Event::Acquired(city), Grant::CapitalRoad) => {
                crate::economy::trade::connect_capital(rules, w, owner, city)
            }
            (Event::TraderMoved(plot), Grant::AnnexTradePlot(radius)) => {
                crate::economy::trade::annex(rules, w, owner, plot, radius)
            }
            (
                Event::Research(tech),
                Grant::FirstEraTechCulture {
                    minimum,
                    science_multiplier,
                },
            ) => {
                // The eight XP2 TEST_ANY lists partition nonrepeatable technologies
                // by era. The completed technology is already in the ownership set.
                let def = rules.tech(tech);
                let p = w.state().players().get(owner).unwrap();
                if def.era >= minimum
                    && !def.repeatable
                    && !rules.techs.iter().any(|other| {
                        other.kind != tech
                            && other.era == def.era
                            && !other.repeatable
                            && p.has_tech(other.kind)
                    })
                {
                    // GrantYieldBasedOnCurrentYieldRate truncates only after scaling.
                    let rate = crate::economy::treasury::science_rate_q8(rules, w.state(), owner);
                    let culture = (rate * i64::from(science_multiplier) / 256) as i32;
                    crate::progression::instant_culture(rules, w, owner, culture * 100);
                }
            }
            (Event::Research(tech), Grant::CapitalUnit(UnitTrigger::Research(required), kind)) => {
                if tech == required
                    && let Some(capital) = w
                        .state()
                        .players()
                        .get(owner)
                        .and_then(|p| p.capital.into_option())
                {
                    crate::economy::construction::grant_exact_in_city(rules, w, capital, kind);
                }
            }
            (Event::Found(city, _), Grant::FoundUnit(k)) => {
                crate::economy::construction::grant_in_city(rules, w, city, k);
            }
            (Event::Found(city, _), Grant::FoundBuilding(b)) => {
                crate::economy::construction::create_building(rules, w, city, b)
            }
            (Event::Found(city, true), Grant::CapitalPopulation(n)) => {
                crate::progression::religion::benefits::change(rules, w, city, |c| {
                    c.population += n
                });
            }
            (Event::Found(city, true), Grant::CapitalUnit(UnitTrigger::CapitalFounded, kind)) => {
                crate::economy::construction::grant_exact_in_city(rules, w, city, kind);
            }
            (Event::Found(_, false), Grant::CapitalPopulation(_) | Grant::CapitalUnit(..)) => {}
            (Event::Kill(unit, ..), Grant::Heal(_, amount))
            | (Event::Camp(Some(unit)), Grant::Heal(_, amount)) => {
                w.edit_unit(unit, |u| {
                    u.hp = u.hp.saturating_add(amount).min(c6_state::Unit::MAX_HP)
                });
            }
            (
                Event::Kill(_, strength, earlier),
                Grant::KillYield {
                    yield_kind,
                    percent,
                    earlier_era_only,
                },
            ) => {
                if earlier_era_only && !earlier {
                    continue;
                }
                // XP2 truncates to whole yield before applying game speed.
                let amount = w.state().game_speed().adjust(strength * percent / 100) * 100;
                match yield_kind {
                    RewardYield::Gold => {
                        if let Some(mut p) = w.player_mut(owner) {
                            *p.gold_mut() += i64::from(amount);
                        }
                    }
                    RewardYield::Culture => {
                        crate::progression::instant_culture(rules, w, owner, amount);
                    }
                    RewardYield::Science => {
                        crate::progression::instant_science(rules, w, owner, amount);
                    }
                    RewardYield::Faith => {
                        if let Some(mut p) = w.player_mut(owner) {
                            *p.faith_mut() += i64::from(amount);
                        }
                    }
                }
            }
            (Event::Camp(None), Grant::Heal(..)) => {}
            (Event::Camp(unit), Grant::CampFaith(n)) => {
                let n = if unit.is_some() {
                    w.state().game_speed().adjust(n)
                } else {
                    n
                };
                *w.player_mut(owner).unwrap().faith_mut() += i64::from(n) * 100
            }
            _ => unreachable!("grant indexed under the wrong hook"),
        }
    }
}
