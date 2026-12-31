//! Start, settlement and combat triggers use the same active sources and
//! predicates as continuous modifiers. Only the effect application writes state.
use crate::WorldMut;
use crate::modifiers::Evaluation;
use c6_core::{CityId, EntityId, PlayerId, PlotId, TechKind, UnitId};
use c6_rules::{Grant, RewardYield, UnitTrigger};
use c6_rules::{ModifierHook, ModifierOp};

pub fn initialize(w: &mut WorldMut<'_>, owner: PlayerId, def: &c6_rules::LeaderDef) {
    w.set_leader(owner, Some(def.leader));
    w.apply_unit_unlocks(owner, &def.unlocks);
    apply(w, owner, Event::Start);
}

/// OnDistrictConstructed counts currently owned completions, even pillaged
/// ones. Losing the last district of a type can make it a first again.
pub(crate) fn first_district(
    w: &mut WorldMut<'_>,

    owner: PlayerId,
    city: CityId,
    kind: c6_core::DistrictKind,
) {
    let r = w.rules();
    use c6_rules::{DistrictRole, RuleFlag};
    let s = w.state();
    let def = r.district(kind);
    if def.role == DistrictRole::Center
        || !Evaluation::for_player(s, owner).has_flag(RuleFlag::FirstDistrictReward)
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
        {
            w.increase_envoys(owner, 1);
        }
        return;
    }
    let p = s.players().get(owner).unwrap();
    let leader = r.leader(p.leader);
    // XP2 tests civilization availability, not ordinary research or queue
    // prerequisites. The building collection order breaks equal-cost ties.
    let mut rows: Vec<_> = r
        .available_buildings()
        .filter(|b| b.district == kind)
        .collect();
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
        crate::economy::complete_item(w, city, crate::state::ProductionItem::Building(k));
    }
}

pub fn found(w: &mut WorldMut<'_>, owner: PlayerId, city: CityId, first: bool) {
    apply(w, owner, Event::Found(city, first));
}

pub(crate) fn acquired(w: &mut WorldMut<'_>, owner: PlayerId, city: CityId) {
    apply(w, owner, Event::Acquired(city));
}

pub(crate) fn conquered(w: &mut WorldMut<'_>, owner: PlayerId, city: CityId) {
    apply(w, owner, Event::Conquered(city));
}

pub(crate) fn route_started(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    origin: CityId,
    destination: CityId,
) {
    apply(w, owner, Event::Route(origin, destination));
}

pub(crate) fn trader_moved(w: &mut WorldMut<'_>, owner: PlayerId, unit: UnitId, plot: PlotId) {
    apply(w, owner, Event::TraderMoved(unit, plot));
}

pub(crate) fn dedicated(w: &mut WorldMut<'_>, owner: PlayerId, d: c6_rules::Dedication) {
    apply(w, owner, Event::Dedication(d));
}

/// Future-era upgrades also apply to robots trained after research.
pub(crate) fn grant_researched_promotions(world: &mut WorldMut<'_>, unit: UnitId) {
    let rules = world.rules();
    let u = world.state().units().get(unit).unwrap();
    let def = rules.unit(u.kind);
    let owner = u.owner;
    if def.flags.ability_tags.matches(c6_rules::AbilityTags::ROBOT) {
        let known = world.state().players().get(owner).unwrap().techs;
        for tech in known.iter_ones() {
            if let Some(promo) = rules.techs[tech].grants_promotion {
                crate::progression::choices::grant(world, unit, promo);
            }
        }
    }
}

pub(crate) fn researched(w: &mut WorldMut<'_>, owner: PlayerId, tech: TechKind) {
    let rules = w.rules();
    if let Some(promo) = rules.tech(tech).grants_promotion {
        for id in w.state().players().get(owner).unwrap().units.clone() {
            if let Some(u) = w.state().units().get(id)
                && rules
                    .unit(u.kind)
                    .flags
                    .ability_tags
                    .matches(c6_rules::AbilityTags::ROBOT)
            {
                crate::progression::choices::grant(w, id, promo);
            }
        }
    }
    if rules.tech(tech).urban_defenses > 0 {
        crate::economy::defenses::research(w, owner);
    }
    if tech == TechKind::Gunpowder
        && w.state().players().get(owner).unwrap().leader == Some(c6_rules::Leader::Suleiman)
    {
        w.add_governor_titles(owner, 1);
    }
    apply(w, owner, Event::Research(tech));
}

pub fn kill(w: &mut WorldMut<'_>, winner: UnitId, loser: UnitId, plot: PlotId) {
    let rules = w.rules();
    let victor = w.state().units().get(winner).unwrap();
    let defeated = w.state().units().get(loser).unwrap();
    let victim = rules.unit(defeated.kind);
    if victim.is_combat() {
        let owner = victor.owner;
        let strength = crate::combat::air::combat_base(w.state(), defeated);
        let culture = victor.kind == c6_core::UnitKind::AmericanRoughRider
            && w.state()
                .players()
                .get(owner)
                .and_then(|p| w.state().cities().get(p.capital))
                .is_some_and(|c| {
                    w.state().board().continent(c.plot) == w.state().board().continent(plot)
                });
        apply(
            w,
            owner,
            Event::Kill(
                winner,
                strength,
                crate::combat::unit_era(w.state(), victor.owner, rules.unit(victor.kind))
                    > crate::combat::unit_era(w.state(), defeated.owner, victim),
                plot,
            ),
        );
        if culture {
            crate::progression::instant_culture(
                w,
                owner,
                w.state().game_speed().adjust(strength / 2) * 100,
            );
        }
    }
}

pub(crate) fn camp(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    plot: c6_core::PlotId,
    unit: Option<UnitId>,
) {
    apply(w, owner, Event::Camp(unit, plot));
    if w.state().players().get(owner).unwrap().leader == Some(c6_rules::Leader::Gilgamesh)
        && let Some(u) = unit.and_then(|id| w.state().units().get(id)).copied()
    {
        crate::movement::villages::activate(w, plot, owner, Some(u));
    }
}

pub(crate) fn foreign_settlement(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
    plot: PlotId,
) {
    apply(w, owner, Event::NewContinent(city, plot));
}

pub(crate) fn golden_age(w: &mut WorldMut<'_>, owner: PlayerId) {
    apply(w, owner, Event::GoldenAge);
}

pub(crate) fn district_completed(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
    kind: c6_core::DistrictKind,
    plot: PlotId,
) {
    apply(w, owner, Event::District(city, kind, plot));
}

#[derive(Clone, Copy)]
enum Event {
    GoldenAge,
    NewContinent(CityId, PlotId),
    District(CityId, c6_core::DistrictKind, PlotId),
    Conquered(CityId),
    Start,
    Acquired(CityId),
    Route(CityId, CityId),
    TraderMoved(UnitId, PlotId),
    Research(TechKind),
    Dedication(c6_rules::Dedication),
    Found(CityId, bool),
    Kill(UnitId, i32, bool, PlotId),
    Camp(Option<UnitId>, PlotId),
}

fn apply(w: &mut WorldMut<'_>, owner: PlayerId, event: Event) {
    let rules = w.rules();

    let leader = w.state().players().get(owner).and_then(|p| p.leader);
    let hook = match event {
        Event::NewContinent(..) => ModifierHook::NewContinentFounded,
        Event::GoldenAge => ModifierHook::GoldenAgeStarted,
        Event::District(..) => ModifierHook::DistrictCompleted,
        Event::Conquered(_) => ModifierHook::CityConquered,
        Event::Start => ModifierHook::GameStart,
        Event::Acquired(_) => ModifierHook::CityAcquired,
        Event::Route(..) => ModifierHook::RouteStarted,
        Event::TraderMoved(..) => ModifierHook::TraderMoved,
        Event::Research(_) => ModifierHook::TechCompleted,
        Event::Dedication(_) => ModifierHook::DedicationSelected,
        Event::Found(..) => ModifierHook::CityFounded,
        Event::Kill(..) => ModifierHook::UnitDefeated,
        Event::Camp(..) => ModifierHook::CampCleared,
    };
    for m in rules.modifiers.triggered(leader, hook) {
        let s = w.state();
        let mut ctx = Evaluation::for_player(s, owner);
        use Event::*;
        match event {
            NewContinent(id, _) | Conquered(id) | Acquired(id) | Found(id, _) => {
                ctx.city = s.cities().get(id)
            }
            Route(from, to) => {
                ctx.city = s.cities().get(from);
                ctx.plot = s.cities().get(to).map(|c| c.plot);
            }
            District(id, _, plot) => {
                ctx.city = s.cities().get(id);
                ctx.plot = Some(plot);
            }
            TraderMoved(id, plot) | Kill(id, _, _, plot) | Camp(Some(id), plot) => {
                ctx.unit = s.units().get(id);
                ctx.plot = Some(plot);
            }
            Camp(None, plot) => ctx.plot = Some(plot),
            _ => {}
        }
        if !ctx.active(m) {
            continue;
        }
        let ModifierOp::Grant(grant) = m.def.op else {
            unreachable!()
        };
        match (event, grant) {
            (Event::GoldenAge, Grant::GoldenAgeTradeCapacity(n))
            | (Event::NewContinent(..), Grant::ForeignContinentTradeCapacity(n)) => {
                w.add_trade_capacity(owner, n);
            }
            (Event::NewContinent(city, plot), Grant::ForeignContinentUnit(class)) => {
                crate::economy::construction::grant_best_unit(w, city, plot, |u| {
                    u.promotion_class == class
                });
            }
            (Event::District(city, kind, plot), Grant::DistrictNavalUnit(needed)) => {
                if needed == kind {
                    crate::economy::construction::grant_best_unit(w, city, plot, |u| {
                        u.domain == c6_rules::Domain::Sea
                    });
                }
            }
            (Event::Conquered(_), Grant::CaptureEureka) => {
                crate::movement::villages::eurekas(w, owner, 1)
            }
            (Event::Conquered(_), Grant::CaptureInspiration) => {
                crate::movement::villages::inspirations(w, owner, 1)
            }
            (Event::Conquered(_), Grant::CaptureHeal(amount)) => {
                for id in w.state().players().get(owner).unwrap().units.clone() {
                    w.set_unit_hp(
                        id,
                        w.unit(id)
                            .hp
                            .saturating_add(amount)
                            .min(crate::state::Unit::MAX_HP),
                    );
                }
            }
            (Event::Start, Grant::StartTech(k)) => {
                w.grant_tech(owner, k);
                w.set_district_discounts(owner, None);
            }
            (Event::Dedication(d), Grant::DedicationBoost(required, era, tech)) => {
                if d == required && w.state().world_era() == era {
                    crate::progression::boost_tech(w, owner, tech);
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
                    crate::economy::construction::grant_exact_in_city(w, capital, kind);
                }
            }
            (Event::Start, Grant::StartBoost(k)) => {
                crate::progression::boost_tech(w, owner, k);
            }
            (Event::Route(_, city) | Event::Acquired(city), Grant::TradingPost(_)) => {
                crate::economy::trade::establish_post(w, owner, city);
            }
            (Event::Acquired(city), Grant::CapitalRoad) => {
                crate::economy::trade::connect_capital(w, owner, city)
            }
            (Event::TraderMoved(_, plot), Grant::AnnexTradePlot(radius)) => {
                crate::economy::trade::annex(w, owner, plot, radius)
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
                    let rate = crate::economy::treasury::science_rate_q8(w.state(), owner);
                    let culture = (rate * i64::from(science_multiplier) / 256) as i32;
                    crate::progression::instant_culture(w, owner, culture * 100);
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
                    crate::economy::construction::grant_exact_in_city(w, capital, kind);
                }
            }
            (Event::Found(city, _), Grant::FoundUnit(k)) => {
                crate::economy::construction::grant_in_city(w, city, k);
            }
            (Event::Found(city, _), Grant::FoundCheapestBuilding) => {
                if let Some(b) = rules
                    .buildings
                    .iter()
                    .filter(|b| {
                        b.cost > 0
                            && crate::economy::construction::can_produce(
                                w.state(),
                                city,
                                crate::state::ProductionItem::Building(b.kind),
                            )
                            .is_ok()
                    })
                    .min_by_key(|b| (b.cost, b.collection_index))
                {
                    crate::economy::construction::create_building(w, city, b.kind);
                }
            }
            (Event::Found(city, true), Grant::CapitalPopulation(n)) => {
                crate::progression::religion::benefits::change_population(
                    w,
                    city,
                    w.cities().get(city).unwrap().population + n,
                );
            }
            (Event::Found(city, true), Grant::CapitalUnit(UnitTrigger::CapitalFounded, kind)) => {
                crate::economy::construction::grant_exact_in_city(w, city, kind);
            }
            (Event::Found(_, false), Grant::CapitalPopulation(_) | Grant::CapitalUnit(..)) => {}
            (Event::Kill(unit, ..), Grant::Heal(_, amount))
            | (Event::Camp(Some(unit), _), Grant::Heal(_, amount)) => {
                w.set_unit_hp(
                    unit,
                    w.unit(unit)
                        .hp
                        .saturating_add(amount)
                        .min(crate::state::Unit::MAX_HP),
                );
            }
            (
                Event::Kill(_, strength, earlier, _),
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
                        w.change_gold(owner, i64::from(amount));
                    }
                    RewardYield::Culture => {
                        crate::progression::instant_culture(w, owner, amount);
                    }
                    RewardYield::Science => {
                        crate::progression::instant_science(w, owner, amount);
                    }
                    RewardYield::Faith => {
                        w.change_faith(owner, i64::from(amount));
                    }
                }
            }
            (Event::Camp(None, _), Grant::Heal(..)) => {}
            (Event::Camp(unit, _), Grant::CampFaith(n)) => {
                let n = if unit.is_some() {
                    w.state().game_speed().adjust(n)
                } else {
                    n
                };
                w.change_faith(owner, i64::from(n) * 100)
            }
            _ => unreachable!("grant indexed under the wrong hook"),
        }
    }
}
