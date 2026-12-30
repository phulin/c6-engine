//! Weighted mission results and counterspy interventions.
use super::{
    Channel, CompiledRules, Effect, GameState, Mission, Outcome, Player, PlayerId, Spy, Station,
    StockIds, WorldMut, bonus, effects, offer_promotion,
};

fn home_bonus(rules: &CompiledRules, player: &Player, offensive: bool) -> i32 {
    player
        .espionage
        .spies
        .iter()
        .flatten()
        .filter(|spy| spy.on_map() && spy.station.is_none_or(|s| s.owner == player.id))
        .flat_map(|&spy| effects(rules, spy))
        .map(|e| match e {
            Effect::GlobalOffense(n) if offensive => i32::from(n),
            Effect::GlobalDefense(n) if !offensive => i32::from(n),
            _ => 0,
        })
        .sum()
}

// XP2 chooses a weighted result in ascending order with a single RNG draw.
// The cumulative distribution is the number of ordered 3d6 rolls at or below n.
pub(super) const CDF: [u32; 16] = [
    1, 4, 10, 20, 35, 56, 81, 108, 135, 160, 181, 196, 206, 212, 215, 216,
];

pub(super) fn roll(world: &mut WorldMut<'_>) -> i32 {
    let draw = world.gameplay_rng().below(216);
    3 + CDF.partition_point(|&n| n <= draw) as i32
}

pub(super) fn result(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    spy: Spy,
    s: Station,
    mission: Mission,
) -> Outcome {
    if mission.base_roll().is_none() {
        return Outcome::Success;
    }
    let state = world.state();
    let Some(city) = state.cities().get(s.city) else {
        return Outcome::Aborted;
    };
    let Some(target) = spy
        .station
        .and_then(|at| super::placement::post_plot(rules, state, at))
    else {
        return Outcome::Aborted;
    };
    let Some(defender) = state.players().get(s.owner) else {
        return Outcome::Aborted;
    };
    let counter = counterspy(rules, state, defender, city.id, target);
    let defense = counter.map_or(0, |(_, agent, adjacent)| {
        i32::from(agent.rank)
            + 3
            + effects(rules, agent)
                .map(|e| match e {
                    Effect::Counter(n) if mission.seduction_applies() => i32::from(n),
                    Effect::Surveillance(n) if adjacent => i32::from(n),
                    _ => 0,
                })
                .sum::<i32>()
    });
    let needed = threshold(rules, state, spy, mission, city, target, actor) + defense;
    let outcome = match (mission, classify(roll(world), needed)) {
        (Mission::FabricateScandal, Outcome::Captured) => Outcome::Killed,
        (_, outcome) => outcome,
    };
    // Every offensive handler awards the host yield and reports the
    // interception before rewarding the guard in its own posting city.
    if matches!(outcome, Outcome::Killed | Outcome::Captured) {
        super::counter_yield(rules, world, s.owner, spy.rank);
        super::notices::intercepted(world, s, actor, Some(mission), outcome == Outcome::Captured);
    }
    // Only a direct interception rewards the agent. The police check on a
    // later escape order has no counterspy attached.
    if matches!(outcome, Outcome::Killed | Outcome::Captured)
        && let Some((index, mut guard, _)) = counter
    {
        if let Some(record) =
            super::history::record(rules, world.state(), s.owner, guard, Outcome::Success)
        {
            world.record_spy_mission(s.owner, record);
        }
        if let Some(at) = guard.station.as_mut() {
            world.spy_notice(
                s.owner,
                at.city,
                super::NoticeKind::CounterspyAssisted {
                    citizen: guard.citizen,
                    mission,
                },
            );
            at.assignment = None;
        }
        offer_promotion(rules, world, s.owner, ids, &mut guard);
        world.edit_spies(s.owner, |agents| agents[index] = Some(guard));
    }
    outcome
}

pub(super) fn counterspy(
    rules: &CompiledRules,
    state: &GameState,
    defender: &Player,
    city: c6_core::CityId,
    target: c6_core::PlotId,
) -> Option<(usize, Spy, bool)> {
    // GetCounterSpy takes the first eligible guard in the defender's
    // live unit list. A returning guard need not own its old slot.
    defender.spies_in_slot_order().find_map(|(i, &agent)| {
        let index = usize::from(i);
        let at = agent.station?;
        if at.owner != defender.id {
            return None;
        }
        let assignment = at.assignment?;
        let post = super::placement::guard_plot(state, at.city, assignment.mission)?;
        let adjacent = state.board().geometry().distance(post, target) < 2;
        let entire_city =
            at.city == city && effects(rules, agent).any(|e| matches!(e, Effect::Surveillance(_)));
        (adjacent || entire_city).then_some((index, agent, adjacent))
    })
}

pub(super) fn threshold(
    rules: &CompiledRules,
    state: &GameState,
    spy: Spy,
    mission: Mission,
    city: &crate::state::City,
    target: c6_core::PlotId,
    actor: PlayerId,
) -> i32 {
    let base = mission.base_roll().expect("offensive operation");
    let defender = state.players().get(city.owner).unwrap();
    let offense = effects(rules, spy)
        .map(|e| match e {
            Effect::Offensive(m, n) if m == mission => i32::from(n),
            _ => 0,
        })
        .sum::<i32>();
    let offense = offense
        + 2 * i32::from(
            state
                .congress()
                .outcome(crate::state::congress::Target::Operation(mission))
                == Some(true),
        );
    // The one-hex defense belongs to the target owner, even when the
    // protected district and the Quarter are administered by different cities.
    let quarter = defender
        .cities
        .iter()
        .filter_map(|&id| state.cities().get(id))
        .flat_map(|c| &c.districts)
        .filter_map(|&id| state.districts().get(id))
        .filter(|d| {
            d.completed
                && !d.pillaged
                && rules.district(d.kind).role == c6_rules::DistrictRole::DiplomaticQuarter
                && state.board().geometry().distance(d.plot, target) < 2
        })
        .count() as i32;
    let consulate = bonus(rules, state, city.owner, Channel::EncampmentSpyDefense);
    let protected = consulate != 0
        && (city.buildings.iter_ones().any(|i| {
            !city.pillaged_buildings.contains(i)
                && rules.buildings[i].envoy == Some(c6_rules::EnvoyBuilding::Consulate)
        }) || city
            .districts
            .iter()
            .filter_map(|&id| state.districts().get(id))
            .any(|d| {
                let def = rules.district(d.kind);
                d.completed
                    && !d.pillaged
                    && def.replaces.map_or(def, |k| rules.district(k)).role
                        == c6_rules::DistrictRole::Encampment
            }));
    base + 2 * quarter + consulate * i32::from(protected)
        - i32::from(spy.rank)
        - offense
        - if state
            .players()
            .get(actor)
            .is_some_and(|p| p.espionage.sources_until(city.owner, city.id) > state.turn())
        {
            super::briefing::SOURCE_BONUS
        } else {
            0
        }
        - bonus(rules, state, actor, Channel::SpyOffense)
        - home_bonus(rules, state.players().get(actor).unwrap(), true)
        + bonus(rules, state, city.owner, Channel::SpyDefense)
        + crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::City,
            Channel::SpyDefense,
            &crate::modifiers::EvalContext::for_city(city.owner, city.id),
        )
        + home_bonus(rules, defender, false)
}
pub(super) fn classify(n: i32, needed: i32) -> Outcome {
    if n >= needed.clamp(8, 18) {
        Outcome::Success
    } else if n >= (needed - 2).clamp(7, 17) {
        Outcome::SuccessMustEscape
    } else if n >= (needed - 3).clamp(6, 16) {
        Outcome::Failure
    } else if n >= (needed - 5).clamp(5, 15) {
        Outcome::MustEscape
    } else if n >= (needed - 7).clamp(4, 14) {
        Outcome::Captured
    } else {
        Outcome::Killed
    }
}
