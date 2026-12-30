//! XP2 samples each empire yield at its own step of activation.
use super::{GameEvent, diplomacy, economy, progression};
use c6_core::{CityId, PlayerId};
use crate::state::{GameState, GovernmentReview};

/// Report city changes in their original interleaved order.
pub(in crate::engine) fn report_city_changes(
    reports: &[crate::state::Report],
    events: &mut Vec<GameEvent>,
) {
    use crate::state::Report;
    {
        events.extend(reports.iter().filter_map(|d| match d {
            Report::Builder(row) => Some(GameEvent::Builder(*row)),
            Report::CityPlot(report) => Some(GameEvent::CityPlot(*report)),
            Report::CityPopulation(row) => Some(GameEvent::CityPopulation(*row)),
            Report::CityReligion(row) => Some(GameEvent::CityReligion(*row)),
            Report::CityLosingLoyalty { player, city } => Some(GameEvent::CityLosingLoyalty {
                player: *player,
                city: *city,
            }),
            Report::CityGrowth(row) => Some(GameEvent::CityGrowth(*row)),
            Report::WonderNotice(row) => Some(GameEvent::WonderNotice(*row)),
            _ => None,
        }));
    }
}

/// Consume once at each settlement boundary. Nested grants can affect
/// either player, in an order that cannot be recovered from ownership masks.
pub(crate) fn report_progress(world: &mut crate::WorldMut<'_>, events: &mut Vec<GameEvent>) {
    use crate::state::Report;
    use crate::state::reports::ResearchCompletion;
    for report in world.take_progress() {
        events.push(match report {
            Report::TradingPostCreated(report) => GameEvent::TradingPostCreated(report),
            Report::ResearchBoosted {
                player,
                reward,
                progress_before,
            } => GameEvent::ResearchBoosted {
                player,
                reward,
                progress_before,
            },
            Report::EnterpriseOpportunity {
                player,
                resource,
                opportunity,
            } => GameEvent::EnterpriseOpportunity {
                player,
                resource,
                opportunity,
            },
            Report::ResourceConsumed {
                player,
                resource,
                amount,
            } => GameEvent::ResourceConsumed {
                player,
                resource,
                amount,
            },
            Report::ResourceDiscovered {
                player,
                plot,
                resource,
            } => GameEvent::ResourceDiscovered {
                player,
                plot,
                resource,
            },
            Report::Government { player, event } => GameEvent::Government { player, event },
            Report::GovernorChanged { player, event } => {
                GameEvent::GovernorChanged { player, event }
            }
            Report::ResearchCompleted(ResearchCompletion::Technology { player, tech }) => {
                GameEvent::TechCompleted { player, tech }
            }
            Report::ResearchCompleted(ResearchCompletion::Civic { player, civic }) => {
                GameEvent::CivicCompleted { player, civic }
            }
            Report::EraScoreAwarded {
                player,
                points,
                total,
                dedication,
            } => GameEvent::EraScoreAwarded {
                player,
                points,
                total,
                dedication,
            },
            Report::PatronageWar {
                a,
                b,
                declared: true,
            } => GameEvent::WarDeclared {
                aggressor: a,
                target: b,
            },
            Report::PatronageWar {
                a,
                b,
                declared: false,
            } => GameEvent::PeaceMade { a, b },
            _ => unreachable!(),
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Live,
    /// Leave other players' diplomacy and tourism clocks alone.
    OwnerForecast,
}

pub(crate) struct Statement {
    pub unused_faith_q8: i64,
    pub gross: economy::IncomeQ8,
    pub tourism: progression::culture::Forecast,
    pub tax: economy::treasury::GoldBudget,
    pub net_precise: i64,
}

/// Sample each rate exactly when its component runs. A single pre-research
/// snapshot misses unlocks, disbands, anarchy recovery and obsolete policies.
pub(crate) fn opening_income(
    rules: &c6_rules::CompiledRules,
    ids: c6_rules::StockIds,
    world: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    cities: &mut Vec<(CityId, economy::OpeningYields)>,
    events: &mut Vec<GameEvent>,
    scope: Scope,
) -> Statement {
    let statement = opening_before_faith(rules, ids, world, actor, cities, events, scope);
    credit_faith(world, actor, statement.gross.faith);
    statement
}

pub(super) fn credit_faith(world: &mut crate::WorldMut<'_>, actor: PlayerId, faith_q8: i64) {
    let mut p = world.player_mut(actor).unwrap();
    p.set_faith_precise(crate::state::income::balance_after(
        p.faith_precise(),
        faith_q8 * crate::state::income::TICK,
    ));
}

pub(super) fn opening_before_faith(
    rules: &c6_rules::CompiledRules,
    ids: c6_rules::StockIds,
    world: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    cities: &mut Vec<(CityId, economy::OpeningYields)>,
    events: &mut Vec<GameEvent>,
    scope: Scope,
) -> Statement {
    let budget = |state: &GameState, cities: &mut Vec<_>| {
        cities.clear();
        economy::treasury::budget(rules, ids, state, actor, |cid, opening| {
            cities.push((cid, opening))
        })
    };

    let mut opening = budget(world.state(), cities);
    let science = opening.total.science;
    if progression::credit_science_q8(rules, world, actor, opening.total.science).is_some() {
        opening = budget(world.state(), cities);
    }
    report_progress(world, events);

    let tax = opening.gold;
    let sample = opening.sample();
    let net_precise = sample.net;
    if scope == Scope::Live {
        world.player_mut(actor).unwrap().set_treasury_income(sample);
    }
    let gold = opening.total.gold;
    if opening.gold.siphoned > 0 {
        economy::treasury::apply_siphon_losses(world, cities);
    }
    let p = world.state().players().get(actor).unwrap();
    // A repeated deficit can lose a Retainers garrison even when
    // the bankruptcy penalty itself stays in the same tier.
    let before_tax = (p.bankruptcy_amenities, p.units.len());
    economy::treasury::settle_precise(rules, world, actor, net_precise, opening.unit_disc, events);

    let expired_deals = match scope {
        Scope::Live => diplomacy::deals::after_tax(rules, world, events),
        Scope::OwnerForecast => diplomacy::deals::forecast_after_tax(rules, world, actor, events),
    };

    if scope == Scope::Live {
        progression::culture::sample_domestic(world, actor);
    }
    // DoCulture resets the review target, but keeps the free change flag
    // from any earlier inspiration. Anarchy ends after taxation.
    world
        .player_mut(actor)
        .unwrap()
        .set_government_review(GovernmentReview::None);
    let restored = progression::government::restore(rules, world, actor);
    let p = world.state().players().get(actor).unwrap();
    if expired_deals || restored || (p.bankruptcy_amenities, p.units.len()) != before_tax {
        opening = budget(world.state(), cities);
    }
    let first_era_turn = world.state().turn() == world.state().era_start_turn();
    let mut p = world.player_mut(actor).unwrap();
    if p.current_civic.is_none() || first_era_turn && p.ages.age != c6_rules::Age::Normal {
        p.set_policy_unlocked_this_turn(true);
    }
    let culture = opening.total.culture;
    let completed = progression::credit_culture_q8(rules, world, actor, opening.total.culture);
    report_progress(world, events);
    let tourism = match scope {
        Scope::Live => {
            progression::culture::settle_with_notices(rules, world, actor, events);
            Default::default()
        }
        Scope::OwnerForecast => progression::culture::forecast(rules, world, actor),
    };
    let expired = progression::expire_policies(rules, world, actor);
    if expired || completed.is_some() {
        opening = budget(world.state(), cities);
    }
    Statement {
        unused_faith_q8: opening.unused_faith_q8,
        tourism,
        gross: economy::IncomeQ8 {
            science,
            gold,
            culture,
            faith: opening.total.faith,
        },
        tax,
        net_precise,
    }
}

/// From passive religion through Governors::DoTurn. Return extraction
/// at collection time for power dispatch following city turns.
pub(super) fn activate_components(
    r: &c6_rules::CompiledRules,
    ids: c6_rules::StockIds,
    w: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    events: &mut Vec<GameEvent>,
) -> [i32; 64] {
    progression::religion::settle_pressure(r, w, actor);
    progression::religion::update_forecasts(r, w);
    progression::religion::check_pantheon_notification(w, actor);
    progression::great_people::settle_great_people(r, ids, w, actor);
    diplomacy::influence_income(r, w, actor);
    // Player diplomacy runs after empire income. Only the
    // subsequent luxury allocation and city turns see the new
    // weariness penalties, including recovery after peace.
    diplomacy::weariness::settle(w, actor);
    diplomacy::congress::report_points(w, actor, events);
    crate::espionage::return_spies(r, w, actor, events);
    crate::climate::reset_consumption(w, actor);
    let extracted = economy::stockpile::collect(r, w, actor);
    progression::parks::settle(w, actor);
    // Player::Units clears forfeited concealment during the fuel
    // pass, before governors and any individual city production.
    let count = w.state().players().get(actor).unwrap().units.len();
    for i in 0..count {
        let id = w.state().players().get(actor).unwrap().units[i];
        if w.state().unit_grants(id).concealment_forfeited {
            w.edit_unit_grants(id, |g| g.concealment_forfeited = false);
        }
    }
    economy::power::military_upkeep(r, w, actor);
    // Governors establish after empire income and stockpiling,
    // in time for this activation's individual city turns.
    diplomacy::influence::advance(r, w, actor);
    // A conversion or quest may have changed patronage.
    super::align_minors(r, w, events);
    extracted
}
