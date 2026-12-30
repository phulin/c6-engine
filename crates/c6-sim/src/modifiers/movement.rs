use super::*;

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

    pub(crate) fn new(
        territory: crate::movement::borders::Territory,
        war: bool,
        vegetation: bool,
        owned: bool,
    ) -> Self {
        use crate::movement::borders::Territory::*;
        match (territory, vegetation) {
            (Neutral, false) => Self::Neutral,
            (Neutral, true) => Self::NeutralVegetation,
            (Friendly, false) => Self::Friendly,
            (Friendly, true) if owned => Self::OwnedVegetation,
            (Friendly, true) => Self::FriendlyVegetation,
            (Enemy, true) if war => Self::HostileVegetation,
            (Enemy, false) if war => Self::Hostile,
            (Enemy, true) => Self::ForeignVegetation,
            (Enemy, false) => Self::Foreign,
        }
    }
    pub(super) fn friendly(self) -> bool {
        matches!(
            self,
            Self::Friendly | Self::FriendlyVegetation | Self::OwnedVegetation
        )
    }
    pub(super) fn enemy(self) -> bool {
        self.at_war() || matches!(self, Self::Foreign | Self::ForeignVegetation)
    }
    pub(super) fn at_war(self) -> bool {
        matches!(self, Self::Hostile | Self::HostileVegetation)
    }
    fn ground(self) -> (bool, bool) {
        (
            !matches!(
                self,
                Self::Neutral | Self::Friendly | Self::Foreign | Self::Hostile
            ),
            matches!(self, Self::OwnedVegetation),
        )
    }
}

pub(crate) fn movement_bonuses(
    rules: &CompiledRules,
    state: &GameState,
    u: &crate::state::Unit,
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
    let ctx = Evaluation::for_unit(rules, state, u, u.plot);
    let table = ctx.table(target);
    let base =
        state.unit_grants(u.id).movement() + table.map_or(0, |t| t.scalars[channel as usize]);
    let mut total = [base; MovementSite::COUNT];
    let apply = |m: &CompiledModifier| {
        let ModifierOp::Add(n) = m.def.op else {
            return;
        };
        if depends_on_territory(&m.def.predicate) {
            for (i, v) in total.iter_mut().enumerate() {
                let mut site = ctx;
                site.movement = Some(MovementSite::ROWS[i]);
                if site.matches(&m.def.predicate) {
                    *v = v.saturating_add(n);
                }
            }
        } else if ctx.matches(&m.def.predicate) {
            for v in &mut total {
                *v = v.saturating_add(n);
            }
        }
    };
    if let Some(table) = table {
        table.rows(channel).for_each(apply);
    } else {
        ctx.catalog(target, channel)
            .filter(|m| ctx.attached(m))
            .for_each(apply);
    }
    total
}

pub(super) fn combat_ground(ctx: &Evaluation, c: CombatEvalFacts) -> (bool, c6_rules::Feature) {
    let state = ctx.state;
    let b = state.board();
    ctx.observer.map_or_else(
        || (b.is_hills(c.defender_plot), b.feature(c.defender_plot)),
        |observer| {
            let m = observer.remembered[c.defender_plot.index()];
            (m.hills, m.feature)
        },
    )
}

/// COLLECTION_UNIT_COMBAT supplies the proposed battle plot for both
/// sides. COLLECTION_OWNER reads the unit's own plot for movement.
pub(super) fn unit_ground(state: &GameState, ctx: &Evaluation) -> Option<(bool, bool)> {
    ctx.movement
        .map(MovementSite::ground)
        .or(ctx.ground)
        .or_else(|| {
            let p = ctx.combat.map(|c| c.defender_plot).or(ctx.plot)?;
            if let Some(viewer) = ctx
                .combat
                .and(ctx.observer)
                .filter(|v| !v.visible.contains(p.index()))
            {
                let m = viewer.remembered[p.index()];
                return Some((m.feature.vegetation(), m.owner() == Some(ctx.owner())));
            }
            Some((
                state.board().feature(p).vegetation(),
                state.board().owner(p) == Some(ctx.owner()),
            ))
        })
}
