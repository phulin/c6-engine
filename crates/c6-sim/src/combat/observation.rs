//! Observation and targeting assistance are two independent unit abilities.
//! Both use the recipient's plot, including its own hex, and test existence
//! rather than counting supporting units.
use super::*;

fn supported(
    state: &crate::state::GameState,
    unit: &Unit,
    plot: PlotId,
    observer: Option<PlayerId>,
    drone_only: bool,
) -> bool {
    let rules = state.rules();

    let qualifies = |id| {
        let Some(source) = state.units().get(id) else {
            return false;
        };
        let flags = rules.unit(source.kind).flags;
        source.hp > 0
            && flags.observation
            && (!drone_only || flags.drone)
            && (source.owner == unit.owner
                || state.diplomacy().get(source.owner, unit.owner).alliance
                || state.suzerain(source.owner) == Some(unit.owner))
            && observer
                .and_then(|id| state.players().get(id))
                .is_none_or(|p| {
                    p.id == source.owner || crate::visibility::sees_unit(state, p, source)
                })
    };
    // Forced placement can split an escort without disbanding it. The
    // group reunites on movement, but a shot from rest uses actual plots.
    if unit.escort.is_some()
        && state
            .units()
            .get(unit.id)
            .is_some_and(|live| live.plot != plot)
        && state.escort_group(unit.id).others(unit.id).any(qualifies)
    {
        return true;
    }
    state
        .board()
        .geometry()
        .in_radius(plot, 1)
        .any(|(p, _)| state.units_at(p).any(qualifies))
}

pub(super) fn targeting_bonus(
    state: &crate::state::GameState,
    u: &Unit,
    plot: PlotId,
    observer: Option<PlayerId>,
) -> i32 {
    // BOMBARD_STR_BUFF_FROM_DRONE adjusts combat strength, with no
    // restriction to attacks or to a particular combat method.
    if state.rules().unit(u.kind).flags.targeting_assist
        && supported(state, u, plot, observer, true)
    {
        5
    } else {
        0
    }
}

/// Keep the upper bound separate from the range at each prospective stop.
#[derive(Clone, Copy)]
pub(crate) struct Reach {
    base: u32,
    forward_observer: bool,
}

impl Reach {
    pub(crate) fn new(s: &GameState, u: &Unit, mode: AttackMode) -> Self {
        let r = s.rules();
        if matches!(mode, AttackMode::Melee | AttackMode::Theological) {
            return Self {
                base: 1,
                forward_observer: false,
            };
        }
        let d = r.unit(u.kind);
        Self {
            base: (i32::from(d.range) + modifiers::unit_bonus(s, u, Channel::AttackRange)).max(0)
                as u32,
            forward_observer: d.flags.forward_observer,
        }
    }
    pub(crate) fn maximum(self) -> u32 {
        self.base + u32::from(self.forward_observer)
    }
    pub(crate) fn at(
        self,
        state: &crate::state::GameState,
        u: &Unit,
        plot: PlotId,
        observer: Option<PlayerId>,
    ) -> u32 {
        self.base + u32::from(self.forward_observer && supported(state, u, plot, observer, false))
    }
}

pub fn attack_range(state: &crate::state::GameState, u: &Unit, mode: AttackMode) -> u32 {
    Reach::new(state, u, mode).at(state, u, u.plot, None)
}

pub fn observed_range(
    state: &crate::state::GameState,
    u: &Unit,
    mode: AttackMode,
    observer: PlayerId,
) -> u32 {
    Reach::new(state, u, mode).at(state, u, u.plot, Some(observer))
}
