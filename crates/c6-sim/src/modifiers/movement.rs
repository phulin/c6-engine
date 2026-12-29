use super::*;

// The start-movement effect uses the diplomacy territory category even at peace.
// The unit requirement instead tests war with the plot owner.
pub(super) fn enemy_territory(state: &GameState, ctx: &EvalContext, pred: &Predicate) -> bool {
    let projected = if matches!(pred, Predicate::AtWarWithPlotOwner) {
        ctx.at_war_with_plot_owner
    } else {
        ctx.enemy_territory
    };
    projected.unwrap_or_else(|| {
        ctx.plot
            .and_then(|plot| state.board().owner(plot))
            .is_some_and(|id| state.is_at_war(ctx.player, id))
    })
}

/// A turn can begin in any diplomatic territory, with or without vegetation.
/// Only friendly territory can be owned by the unit's player.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum MovementSite {
    Neutral,
    Friendly,
    Foreign,
    NeutralVegetation,
    FriendlyVegetation,
    ForeignVegetation,
    OwnedVegetation,
    Hostile,
    HostileVegetation,
}

impl MovementSite {
    pub const COUNT: usize = 9;
    pub const ROWS: [Self; Self::COUNT] = [
        Self::Neutral,
        Self::Friendly,
        Self::Foreign,
        Self::NeutralVegetation,
        Self::FriendlyVegetation,
        Self::ForeignVegetation,
        Self::OwnedVegetation,
        Self::Hostile,
        Self::HostileVegetation,
    ];

    pub(super) fn apply(self, ctx: &mut EvalContext) {
        use MovementSite::*;
        ctx.friendly_territory = Some(matches!(
            self,
            Friendly | FriendlyVegetation | OwnedVegetation
        ));
        let hostile = matches!(self, Hostile | HostileVegetation);
        ctx.at_war_with_plot_owner = Some(hostile);
        ctx.enemy_territory = Some(hostile || matches!(self, Foreign | ForeignVegetation));
        ctx.unit_ground = Some((
            matches!(
                self,
                NeutralVegetation
                    | FriendlyVegetation
                    | ForeignVegetation
                    | OwnedVegetation
                    | HostileVegetation
            ),
            matches!(self, OwnedVegetation),
        ));
    }
}

pub(crate) fn movement_bonuses(
    rules: &CompiledRules,
    state: &GameState,
    u: &c6_state::Unit,
) -> [i32; MovementSite::COUNT] {
    fn depends_on_territory(pred: &Predicate) -> bool {
        match pred {
            Predicate::UnitOnVegetation { .. }
            | Predicate::FriendlyTerritory
            | Predicate::EnemyTerritory
            | Predicate::AtWarWithPlotOwner => true,
            Predicate::All(list) | Predicate::Any(list) => list.iter().any(depends_on_territory),
            Predicate::Not(inner) => depends_on_territory(inner),
            _ => false,
        }
    }
    let target = TargetKind::Unit;
    let channel = Channel::MovementAllowance;
    let leader = state.players().get(u.owner).and_then(|p| p.leader);
    let mut ctx = EvalContext::for_unit(u.owner, u.id, u.plot);
    let mut total = [state.unit_grants(u.id).movement(); MovementSite::COUNT];
    let shared = rules
        .modifiers
        .candidates(target, channel, Some(&u.promotions));
    for m in shared
        .iter()
        .chain(rules.modifiers.traits(leader, target, channel))
    {
        let ModifierOp::Add(n) = m.def.op else {
            continue;
        };
        if !source_is_active(state, &ctx, m.source) {
            continue;
        }
        if depends_on_territory(&m.def.predicate) {
            for (i, v) in total.iter_mut().enumerate() {
                MovementSite::ROWS[i].apply(&mut ctx);
                if predicate_matches(rules, state, &ctx, &m.def.predicate) {
                    *v = v.saturating_add(n);
                }
            }
        } else if predicate_matches(rules, state, &ctx, &m.def.predicate) {
            for v in &mut total {
                *v = v.saturating_add(n);
            }
        }
    }
    total
}

pub(super) fn combat_ground(state: &GameState, c: CombatEvalFacts, pred: &Predicate) -> bool {
    let b = state.board();
    let (hills, feature) = c
        .observer
        .and_then(|id| state.players().get(id))
        .map_or_else(
            || (b.is_hills(c.defender_plot), b.feature(c.defender_plot)),
            |observer| {
                let m = observer.remembered[c.defender_plot.index()];
                (m.hills, m.feature)
            },
        );
    match pred {
        Predicate::CombatOnHills => hills,
        Predicate::CombatInWoods => feature == c6_rules::Feature::Woods,
        Predicate::CombatOnRoughTerrain => hills || feature.vegetation(),
        _ => unreachable!(),
    }
}

/// COLLECTION_UNIT_COMBAT supplies the proposed battle plot for both
/// sides. COLLECTION_OWNER reads the unit's own plot for movement.
pub(super) fn unit_ground(state: &GameState, ctx: &EvalContext) -> Option<(bool, bool)> {
    ctx.unit_ground.or_else(|| {
        let p = ctx.combat.map(|c| c.defender_plot).or(ctx.plot)?;
        if let Some(viewer) = ctx
            .combat
            .and_then(|c| c.observer)
            .and_then(|id| state.players().get(id))
            .filter(|v| !v.visible.contains(p.index()))
        {
            let m = viewer.remembered[p.index()];
            return Some((m.feature.vegetation(), m.owner() == Some(ctx.player)));
        }
        Some((
            state.board().feature(p).vegetation(),
            state.board().owner(p) == Some(ctx.player),
        ))
    })
}
