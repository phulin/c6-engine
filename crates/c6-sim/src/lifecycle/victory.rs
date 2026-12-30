use super::*;

/// TeamHasHighestScore tests every tied row against the querying team's
/// own raw line items. The rows stay tied, so the lowest team ID wins.
pub(crate) fn score_leader(r: &CompiledRules, s: &GameState) -> Option<PlayerId> {
    s.players()
        .iter()
        .filter(|(id, p)| {
            p.alive && p.kind == PlayerKind::Major && s.team_representative(*id) == Some(*id)
        })
        .max_by_key(|(_, leader)| {
            let total: i64 = s
                .players()
                .iter()
                .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major && p.team == leader.team)
                .map(|(id, _)| i64::from(victory_score(r, s, id)))
                .sum();
            (total, std::cmp::Reverse(leader.team))
        })
        .map(|(id, _)| id)
}

/// Evaluate all enabled tracks on a snapshot. The engine checks the
/// individual requirements only on the events to which they subscribe.
pub fn evaluate_victory(s: &GameState) -> Option<Victory> {
    if s.victory().is_some() || s.pending_capture().is_some() {
        return s.victory();
    }
    if let Some(v) = s.pending_victory() {
        return Some(v);
    }
    // The inter-round voting phase has no active team. Even at the
    // calendar limit, turn-start requirements wait for the tally.
    if !s.congress().agenda.is_empty() {
        return None;
    }
    if s.reached_turn_limit() && !s.victory_options().score {
        return None;
    }
    first(
        s,
        [
            score(c6_rules::stock_rules().0, s),
            conquest(s),
            crate::progression::culture::evaluate_culture_victory(s),
            crate::progression::religion::evaluate_religious_victory(s),
            s.players()
                .iter()
                .filter_map(|(id, _)| science(s, id))
                .min_by_key(|v| s.victory_priority(v.winner)),
            diplomatic(s, None),
        ],
    )
}

// XP2 registers requirements in team order, then victory-definition row
// order. Signal listeners run synchronously in registration order. A tie
// within one team keeps the first of the supplied definition rows.
fn first<const N: usize>(s: &GameState, rows: [Option<Victory>; N]) -> Option<Victory> {
    rows.into_iter()
        .flatten()
        .min_by_key(|v| s.victory_priority(v.winner))
}

pub(crate) fn science(s: &GameState, actor: PlayerId) -> Option<Victory> {
    let p = s.players().get(actor)?;
    if s.victory_options().science
        && p.alive
        && p.kind == PlayerKind::Major
        && p.space.space_stage >= 4
        && p.space.expedition_distance >= c6_rules::SpaceProject::distance(s.game_speed())
    {
        Some(result(
            s,
            s.team_representative(actor)?,
            VictoryKind::Science,
        ))
    } else {
        None
    }
}

fn result(s: &GameState, winner: PlayerId, kind: VictoryKind) -> Victory {
    Victory {
        winner,
        kind,
        turn: s.turn(),
    }
}

fn score(r: &CompiledRules, s: &GameState) -> Option<Victory> {
    if !s.reached_turn_limit() || !s.victory_options().score {
        return None;
    }
    score_leader(r, s).map(|winner| result(s, winner, VictoryKind::Score))
}

fn diplomatic(s: &GameState, activating: Option<PlayerId>) -> Option<Victory> {
    if !s.victory_options().diplomacy {
        return None;
    }
    let (id, _) = s
        .players()
        .iter()
        .filter(|(id, p)| {
            p.alive
                && p.kind == PlayerKind::Major
                && activating.is_none_or(|actor| s.same_team(actor, *id))
                && p.diplomatic_victory_points >= crate::state::congress::DIPLOMATIC_VICTORY_POINTS
        })
        .min_by_key(|(id, _)| s.victory_priority(*id))?;
    Some(result(
        s,
        s.team_representative(id)?,
        VictoryKind::Diplomacy,
    ))
}

/// GameTurnMaxReached, TouristsExceedStaycationers and TeamDiplomaticVictory
/// are notified before scoring and research. Cultural comparisons refresh
/// for every major activation, diplomatic points only for the active team.
pub(crate) fn activation_victory(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
) -> Option<Victory> {
    if s.victory().is_some() || s.pending_capture().is_some() {
        return None;
    }
    if let Some(v) = s.pending_victory() {
        return Some(v);
    }
    let timed = score(r, s);
    if s.players().get(actor)?.kind != PlayerKind::Major {
        return timed;
    }
    first(
        s,
        [
            timed,
            crate::progression::culture::evaluate_culture_victory(s),
            diplomatic(s, Some(actor)),
        ],
    )
}

/// Player destruction removes a rival from each opposing collection, so
/// both comparisons can become satisfied between activations.
pub(crate) fn action_victory(s: &GameState, lost_major: bool) -> Option<Victory> {
    if s.victory().is_some() || s.phase() == crate::state::Phase::Finished {
        return None;
    }
    if let Some(v) = s.pending_victory() {
        return Some(v);
    }
    let capitals = conquest(s);
    if !lost_major {
        return capitals;
    }
    first(
        s,
        [
            capitals,
            crate::progression::culture::evaluate_culture_victory(s),
            crate::progression::religion::evaluate_religious_victory(s),
        ],
    )
}

/// The transferred city dispatches OnCityBuilt before population and
/// religion are restored. A satisfied TeamDominationVictory is permanent,
/// even if the subsequent disposition gives the capital away.
pub(super) fn city_acquired(world: &mut crate::WorldMut<'_>) {
    let s = world.state();
    if s.victory_options().domination
        && s.victory().is_none()
        && s.pending_victory().is_none()
        && let Some(v) = conquest(s)
    {
        world.claim_victory(v);
    }
}

fn conquest(s: &GameState) -> Option<Victory> {
    let options = s.victory_options();
    let mut first = None;
    let mut split = false;
    let mut capitals_ready = true;
    let mut capital_holder = None;
    for (id, p) in s.players().iter() {
        if p.kind != PlayerKind::Major {
            continue;
        }
        if p.alive {
            let representative = *first.get_or_insert(id);
            split |= !s.same_team(representative, id);
            // XP2 uses peak city count, including cities acquired by
            // transfer before the first settlement.
            capitals_ready &= s.ever_had_city(id);
        }
        // Destroyed capitals disappear from the requirement. A major's
        // original capital held by a minor or Free Cities still blocks.
        if options.domination
            && let Some(city) = s.cities().get(p.original_capital)
            && city.is_original_capital
            && s.players()
                .get(city.original_owner)
                .is_some_and(|owner| owner.kind == PlayerKind::Major)
            && s.players().get(city.owner).is_some_and(|owner| owner.alive)
        {
            let holder = *capital_holder.get_or_insert(city.owner);
            capitals_ready &= s.same_team(holder, city.owner);
        }
    }
    let first = first?;
    if !options.domination && !split {
        return Some(result(s, first, VictoryKind::LastStanding));
    }
    if options.domination {
        if !split
            && s.players()
                .iter()
                .all(|(id, p)| !p.alive || s.same_team(first, id))
        {
            return Some(result(s, first, VictoryKind::Domination));
        }
        if capitals_ready
            && let Some(winner) = s.team_representative(capital_holder.unwrap_or(first))
            && s.players().get(winner)?.kind == PlayerKind::Major
        {
            return Some(result(s, winner, VictoryKind::Domination));
        }
    }
    None
}
