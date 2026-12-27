//! One movement calculation may inspect a displacement bound and then enumerate stops.
//! Hold its inputs on the stack and consume them when the search starts.
use super::*;

pub(in crate::movement) struct Start {
    pub cursor: Unit,
    pub land_remaining: Option<Mp>,
    refill: Option<Refill>,
}
pub(super) struct Refill {
    pub profile: UnitMoveProfile,
    pub landing: Option<Box<(UnitMoveProfile, [usize; crate::movement::profile::CAPACITY])>>,
    pub commanders: Vec<(usize, Option<PlotId>, u32)>,
    pub maximum: Mp,
}

impl Start {
    pub(in crate::movement) fn restored(
        r: &CompiledRules,
        state: &GameState,
        mut cursor: Unit,
    ) -> Self {
        cursor.exit_cost = Mp::ZERO;
        let land_remaining = crate::movement::escorts::landing(r, state, &cursor)
            .map(|land| crate::movement::formation_moves(r, state, &land, land.embarked, true));
        Self {
            cursor,
            land_remaining,
            refill: None,
        }
    }

    pub(in crate::movement) fn new(r: &CompiledRules, state: &GameState, u: &Unit) -> Option<Self> {
        let cursor = crate::movement::formation_cursor(r, state, *u).ok()?;
        let land_remaining = crate::movement::escorts::landing(r, state, u).map(|m| m.movement);
        Some(Self {
            cursor,
            land_remaining,
            refill: None,
        })
    }

    fn resolve(
        &mut self,
        r: &CompiledRules,
        state: &GameState,
        u: &Unit,
        view: NavView,
    ) -> Option<&Refill> {
        if self.refill.is_none() {
            let profile = UnitMoveProfile::new(r, state, u)?;
            let landing = profile.without_ships().map(Box::new);
            let commanders: Vec<_> = commanders(r, state, u, view).collect();
            let maximum = profile
                .maximum()
                .max(landing.as_deref().map_or(Mp::ZERO, |v| v.0.maximum()))
                .add_signed_whole(i32::from(!commanders.is_empty()));
            self.refill = Some(Refill {
                profile,
                landing,
                commanders,
                maximum,
            });
        }
        self.refill.as_ref()
    }

    pub(in crate::movement) fn next_budget(
        &mut self,
        r: &CompiledRules,
        state: &GameState,
        u: &Unit,
    ) -> Option<Mp> {
        self.resolve(r, state, u, NavView::Observed(u.owner))
            .map(|data| data.maximum)
    }

    pub(super) fn finish(
        &mut self,
        r: &CompiledRules,
        state: &GameState,
        u: &Unit,
        view: NavView,
    ) -> Option<Refill> {
        self.resolve(r, state, u, view)?;
        self.refill.take()
    }
}

pub(in crate::movement) fn run<const SINGLE: bool>(
    r: &CompiledRules,
    state: &GameState,
    nav: &mut Navigation,
    s: &mut PathScratch,
    u: &Unit,
    view: NavView,
    target: Target<'_>,
    limit: usize,
) -> bool {
    run_prepared::<SINGLE>(r, state, nav, s, u, view, target, limit, None)
}
