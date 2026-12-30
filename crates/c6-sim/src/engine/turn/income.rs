//! XP2 samples each empire yield at its own step of activation.
use super::{GameEvent, Simulator, diplomacy, economy, progression};
use c6_core::{CityId, PlayerId};
use c6_state::{GameState, GovernmentReview};

/// Publish city changes in their original interleaved order.
pub(in crate::engine) fn report_city_changes(
    log: &c6_state::DeltaLog,
    events: &mut Vec<GameEvent>,
) {
    use c6_state::{Delta, DirtyMask};
    let reports = DirtyMask::CITY_PLOT | DirtyMask::BUILDER;
    if log.dirty().has(reports) {
        events.extend(log.entries().iter().filter_map(|d| match d {
            Delta::Builder(row) => Some(GameEvent::Builder(*row)),
            Delta::CityPlot(report) => Some(GameEvent::CityPlot(*report)),
            Delta::CityPopulation(row) => Some(GameEvent::CityPopulation(*row)),
            Delta::CityReligion(row) => Some(GameEvent::CityReligion(*row)),
            Delta::CityLosingLoyalty { player, city } => Some(GameEvent::CityLosingLoyalty {
                player: *player,
                city: *city,
            }),
            Delta::CityGrowth(row) => Some(GameEvent::CityGrowth(*row)),
            Delta::WonderNotice(row) => Some(GameEvent::WonderNotice(*row)),
            _ => None,
        }));
    }
}

/// Consume once at each settlement boundary. Nested grants can affect
/// either player, in an order that cannot be recovered from ownership masks.
pub(crate) fn report_progress(world: &mut c6_state::WorldMut<'_>, events: &mut Vec<GameEvent>) {
    use c6_state::Delta;
    use c6_state::delta::ResearchCompletion;
    for delta in world.take_progress() {
        events.push(match delta {
            Delta::TradingPostCreated(report) => GameEvent::TradingPostCreated(report),
            Delta::ResearchBoosted {
                player,
                reward,
                progress_before,
            } => GameEvent::ResearchBoosted {
                player,
                reward,
                progress_before,
            },
            Delta::EnterpriseOpportunity {
                player,
                resource,
                opportunity,
            } => GameEvent::EnterpriseOpportunity {
                player,
                resource,
                opportunity,
            },
            Delta::ResourceConsumed {
                player,
                resource,
                amount,
            } => GameEvent::ResourceConsumed {
                player,
                resource,
                amount,
            },
            Delta::ResourceDiscovered {
                player,
                plot,
                resource,
            } => GameEvent::ResourceDiscovered {
                player,
                plot,
                resource,
            },
            Delta::Government { player, event } => GameEvent::Government { player, event },
            Delta::GovernorChanged { player, event } => {
                GameEvent::GovernorChanged { player, event }
            }
            Delta::ResearchCompleted(ResearchCompletion::Technology { player, tech }) => {
                GameEvent::TechCompleted { player, tech }
            }
            Delta::ResearchCompleted(ResearchCompletion::Civic { player, civic }) => {
                GameEvent::CivicCompleted { player, civic }
            }
            Delta::EraScoreAwarded {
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
            Delta::PatronageWar {
                a,
                b,
                declared: true,
            } => GameEvent::WarDeclared {
                aggressor: a,
                target: b,
            },
            Delta::PatronageWar {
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
    world: &mut c6_state::WorldMut<'_>,
    actor: PlayerId,
    cities: &mut Vec<(CityId, economy::OpeningYields)>,
    events: &mut Vec<GameEvent>,
    scope: Scope,
) -> Statement {
    let statement = opening_before_faith(rules, ids, world, actor, cities, events, scope);
    credit_faith(world, actor, statement.gross.faith);
    statement
}

pub(super) fn credit_faith(world: &mut c6_state::WorldMut<'_>, actor: PlayerId, faith_q8: i64) {
    let mut p = world.player_mut(actor).unwrap();
    p.set_faith_precise(c6_state::income::balance_after(
        p.faith_precise(),
        faith_q8 * c6_state::income::TICK,
    ));
}

pub(super) fn opening_before_faith(
    rules: &c6_rules::CompiledRules,
    ids: c6_rules::StockIds,
    world: &mut c6_state::WorldMut<'_>,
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

impl Simulator {
    /// From passive religion through Governors::DoTurn. Return extraction
    /// at collection time for power dispatch following city turns.
    pub(super) fn activate_components(
        &mut self,
        actor: PlayerId,
        events: &mut Vec<GameEvent>,
    ) -> [i32; 64] {
        let mut sight_changed;
        let start = self.deltas.entries().len();
        let extracted = {
            let mut world = self.state.world_mut(&mut self.deltas);
            progression::religion::settle_pressure(&self.rules, &mut world, actor);
            progression::religion::update_forecasts(&self.rules, &mut world);
            progression::religion::check_pantheon_notification(&mut world, actor);
            progression::great_people::settle_great_people(
                &self.rules,
                self.stock_ids,
                &mut world,
                actor,
            );
            diplomacy::influence_income(&self.rules, &mut world, actor);
            // Player diplomacy runs after empire income. Only the
            // subsequent luxury allocation and city turns see the new
            // weariness penalties, including recovery after peace.
            diplomacy::weariness::settle(&mut world, actor);
            diplomacy::congress::report_points(&mut world, actor, events);
            sight_changed = crate::espionage::return_spies(&self.rules, &mut world, actor, events);
            crate::climate::reset_consumption(&mut world, actor);
            let extracted = economy::stockpile::collect(&self.rules, &mut world, actor);
            progression::parks::settle(&mut world, actor);
            // Player::Units clears forfeited concealment during the fuel
            // pass, before governors and any individual city production.
            let count = world.state().players().get(actor).unwrap().units.len();
            for i in 0..count {
                let id = world.state().players().get(actor).unwrap().units[i];
                if world.state().unit_grants(id).concealment_forfeited {
                    world.edit_unit_grants(id, |g| g.concealment_forfeited = false);
                    sight_changed = true;
                }
            }
            economy::power::military_upkeep(&self.rules, &mut world, actor);
            // Governors establish after empire income and stockpiling,
            // in time for this activation's individual city turns.
            sight_changed |= diplomacy::influence::advance(&self.rules, &mut world, actor);
            extracted
        };
        // A conversion or a quest can shift patronage before Governors,
        // even if no governor or spy arrives this turn.
        if sight_changed
            || self.deltas.entries()[start..]
                .iter()
                .any(|d| matches!(d, c6_state::Delta::DiplomacyChanged { .. }))
        {
            // Preserve what was seen on arrival even if a later operation
            // or city transfer removes the source this turn.
            self.runtime
                .sync_spatial(&self.rules, &self.state, &mut self.deltas);
            self.publish_contact_effects(events);
        }
        extracted
    }
}
