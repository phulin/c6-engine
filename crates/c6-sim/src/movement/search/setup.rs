//! One movement calculation may inspect a displacement bound and then enumerate stops.
//! Hold its inputs on the stack and consume them when the search starts.
use super::*;

pub(in crate::movement) struct Start {
    pub cursor: Unit,
    pub land_remaining: Option<Mp>,
    pub landing_start: bool,
    refill: Option<Refill>,
}
pub(super) struct Refill {
    pub profile: UnitMoveProfile,
    pub landing: Option<Box<(UnitMoveProfile, [usize; crate::movement::profile::CAPACITY])>>,
    pub commanders: Vec<commanders::Source>,
    pub(super) emergencies: Vec<(c6_core::PlayerId, i32)>,
    pub maximum: Mp,
}

impl Start {
    /// A forecast can supply a capped personal balance. Restore the
    /// formation from its profile without reapplying live movement locks.
    pub(in crate::movement) fn restored(
        r: &CompiledRules,
        state: &GameState,
        u: &Unit,
        view: NavView,
        personal: Option<Mp>,
    ) -> Option<Self> {
        let mut cursor = *u;
        cursor.moved_into_zoc = false;
        cursor.has_moved = false;
        if personal.is_none() {
            if !crate::movement::orders::accepts_move_to(r, u) {
                return None;
            }
            cursor.plot = state.formation_plot(u);
        }
        let mut start = Self {
            cursor,
            land_remaining: None,
            landing_start: true,
            refill: None,
        };
        let profile = &start.resolve(r, state, u, view)?.profile;
        let moves = if u.escort.is_some() {
            let water = if profile.naval_lead() {
                !TileNav::live(r, state, cursor.plot).land()
            } else {
                u.embarked
            };
            profile.initial(r, state, &cursor, view, water, false)
        } else {
            personal.unwrap_or_else(|| profile.initial(r, state, u, view, u.embarked, false))
        };
        start.land_remaining =
            crate::movement::escorts::landing_in(r, state, &cursor, view).map(|land| {
                profile.initial(
                    r,
                    state,
                    &Unit {
                        plot: land.plot,
                        ..cursor
                    },
                    view,
                    land.embarked,
                    true,
                )
            });
        start.cursor.movement = moves;
        start.cursor.movement_start = moves;
        Some(start)
    }

    pub(in crate::movement) fn new(
        r: &CompiledRules,
        state: &GameState,
        u: &Unit,
        view: NavView,
    ) -> Option<Self> {
        if !crate::movement::orders::accepts_move_to(r, u) {
            return None;
        }
        let cursor = crate::movement::escorts::cursor_in(r, state, *u, view).ok()?;
        let land = crate::movement::escorts::landing_in(r, state, u, view);
        Some(Self {
            cursor,
            land_remaining: land.map(|m| m.movement),
            landing_start: land.is_some_and(|m| !m.has_moved && m.movement == m.movement_start),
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
            let profile = UnitMoveProfile::in_view(r, state, u, view)?;
            let landing = profile.without_ships().map(Box::new);
            let commanders: Vec<_> = commanders(r, state, u, view).collect();
            // Emergency movement applies to every member in the target's
            // territory. Keep the owner distinct from the diplomacy class.
            let mut emergencies = Vec::new();
            if !state.congress().emergencies.is_empty() {
                for (id, _) in state.players().iter() {
                    let bonus = state.congress().emergency_movement(u.owner, Some(id));
                    if bonus > 0 {
                        emergencies.push((id, bonus));
                    }
                }
            }
            let extra = emergencies
                .iter()
                .map(|&(_, n)| n)
                .max()
                .unwrap_or_default();
            let maximum = profile
                .maximum()
                .max(landing.as_deref().map_or(Mp::ZERO, |v| v.0.maximum()))
                .add_signed_whole(
                    extra
                        + i32::from(
                            commanders::bonuses(&commanders, |_| true)
                                .into_iter()
                                .max()
                                .unwrap(),
                        ),
                );
            self.refill = Some(Refill {
                profile,
                landing,
                commanders,
                emergencies,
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

impl Query<'_> {
    #[inline]
    pub(super) fn water<const SOLO: bool>(&self, p: PlotId, embarked: bool) -> bool {
        embarked || !SOLO && self.profile.naval_lead() && self.nav.embarked(p)
    }
    fn emergency(&self, plot: PlotId) -> i32 {
        self.emergencies
            .iter()
            .find_map(|&(owner, amount)| (self.nav.owner(plot) == Some(owner)).then_some(amount))
            .unwrap_or_default()
    }
    pub(super) fn refill<const SOLO: bool>(&self, a: Arrival) -> Mp {
        self.allowance::<SOLO>(
            a.plot,
            self.water::<SOLO>(a.plot, a.embarked),
            a.land_remaining.is_none(),
        )
    }
    #[inline]
    pub(super) fn allowance<const SOLO: bool>(
        &self,
        plot: PlotId,
        water: bool,
        detached: bool,
    ) -> Mp {
        self.base_allowance::<SOLO>(plot, water, detached)
            .add_signed_whole(self.emergency(plot))
    }
    #[inline]
    fn base_allowance<const SOLO: bool>(&self, plot: PlotId, water: bool, detached: bool) -> Mp {
        // Standard 45, 179187. The heavy chariot starts with its live
        // clear-terrain bonus, but the ordered path refills two points
        // even after a voluntary stop on flat plains. Keep the bonus for
        // reachability and the unit's own movement checks.
        let clear =
            (self.projection.is_none() || self.planning()) && self.nav.tile(plot).clear_start();
        if SOLO {
            return self
                .profile
                .lead_allowance(self.nav.territory(plot), water, clear);
        }
        let led = self.bonuses_at(plot);
        if detached && let Some((land, i)) = self.landing.as_deref() {
            let led = i.map(|k| led[k]);
            return land.commanded(self.nav.territory(plot), water, clear, led);
        }
        self.profile
            .commanded(self.nav.territory(plot), water, clear, led)
    }

    // The attacker's own movement can outlast a slower escort or
    // run out while another member is sharing movement.
    pub(super) fn lead_refill(&self, at: Arrival) -> Mp {
        let led = self.bonuses_at(at.plot)[0];
        self.profile
            .lead_allowance(
                self.nav.territory(at.plot),
                at.embarked,
                self.nav.tile(at.plot).clear_start(),
            )
            .add_signed_whole(i32::from(led) + self.emergency(at.plot))
    }
}
