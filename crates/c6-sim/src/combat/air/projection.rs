//! Air exchanges independent of current order availability. A defensive
//! projection has no access to enemy orders, movement or hidden support.
use super::*;
use crate::combat::{AttackPlan, COMBAT_FORECAST_ROLL, CombatTarget};
use c6_rules::{AttackMode, FormationClass};

#[derive(Clone, Copy)]
pub(in crate::combat) struct Projection {
    pub viewer: PlayerId,
    pub primary: UnitId,
}

impl Projection {
    // Formation movement places land members together. Ships detach on
    // landing. A displaced escort stays put when forecasting from rest.
    pub(in crate::combat) fn follows(self, s: &GameState, u: &Unit, plot: PlotId) -> bool {
        let r = s.rules();
        u.escort.is_some()
            && s.units()
                .get(self.primary)
                .is_some_and(|lead| lead.plot != plot && lead.escort == u.escort)
            && (r.unit(u.kind).domain != Domain::Sea
                || !crate::movement::projected_mooring(s, self.viewer, plot))
    }

    pub(super) fn observes(self, s: &GameState, u: &Unit) -> bool {
        u.owner == self.viewer
            || s.players()
                .get(self.viewer)
                .is_some_and(|p| crate::visibility::sees_unit(s, p, u))
    }
}

/// Includes the XP retained by owned survivors and all aircraft lost
/// with a carrier, including fighters deployed away from the target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefenseForecast {
    pub strike: Forecast,
    pub defender_xp: u16,
    pub interceptor_xp: Option<u16>,
    pub lost_flights: Vec<UnitId>,
}

pub fn project_defense(
    state: &crate::state::GameState,
    viewer: PlayerId,
    primary: UnitId,
    attacker: UnitId,
    plot: PlotId,
) -> Option<DefenseForecast> {
    let r = state.rules();

    let observer = state.players().get(viewer)?;
    let defender = state.units().get(primary).filter(|u| u.owner == viewer)?;
    let plane = state.units().get(attacker)?;
    let d = r.unit(defender.kind);
    let a = r.unit(plane.kind);
    let projection = Projection { viewer, primary };
    if plot.index() >= state.board().plot_count()
        || !observer.discovered.contains(plot.index())
        || !state.is_at_war(viewer, plane.owner)
        || !projection.observes(state, plane)
        || a.domain != Domain::Air
        || !d.on_primary_layer()
        || d.formation == FormationClass::Civilian
        || (a.bombard > a.ranged && d.domain == Domain::Air)
    {
        return None;
    }
    let target = CombatTarget::Unit(primary);
    let defense = defense::select(
        state,
        CombatTarget::Unit(attacker),
        plot,
        Some(target),
        Some(projection),
    );
    let plan = AttackPlan {
        priority: false,
        attacker,
        mode: if a.bombard > a.ranged {
            AttackMode::Bombard
        } else {
            AttackMode::Ranged
        },
        target,
        target_plot: plot,
        defense,
    };
    let (combat, exchange) =
        strike::simulate_for(state, plan, Some(projection), || COMBAT_FORECAST_ROLL);
    let destroyed = combat.defender_damage >= i32::from(defender.hp);
    let lost_flights = if destroyed && d.air_slots > 0 {
        state
            .flights()
            .iter()
            .filter(|f| f.base == Base::Carrier(primary))
            .map(|f| f.unit)
            .collect()
    } else {
        Vec::new()
    };
    let credit = crate::progression::experience::credited;
    let interceptor_xp = defense.interceptor.and_then(|id| {
        let u = state.units().get(id).filter(|u| u.owner == viewer)?;
        Some(
            if lost_flights.contains(&id) || exchange.interceptor_damage >= i32::from(u.hp) {
                0
            } else {
                credit(state, u, exchange.interceptor_xp)
            },
        )
    });
    Some(DefenseForecast {
        strike: Forecast::new(plan, combat, defense, &exchange),
        defender_xp: if destroyed {
            0
        } else {
            credit(state, defender, exchange.defender_xp)
        },
        interceptor_xp,
        lost_flights,
    })
}

/// Same target search and exchange as a live mission, without checking
/// range, remaining movement or attacks. Do not expose the unfiltered plan.
pub fn project_strike(
    state: &crate::state::GameState,
    actor: PlayerId,
    unit: UnitId,
    mode: AttackMode,
    plot: PlotId,
) -> Option<Forecast> {
    let r = state.rules();

    let p = state.players().get(actor)?;
    if plot.index() >= state.board().plot_count() || !p.visible.contains(plot.index()) {
        return None;
    }
    let u = state.units().get(unit).filter(|u| u.owner == actor)?;
    let d = r.unit(u.kind);
    if d.domain != Domain::Air || !d.supports_attack_mode(mode) {
        return None;
    }
    let target = target(state, u, plot)?;
    let defense = choose_defense(state, CombatTarget::Unit(unit), plot, Some(target));
    let plan = AttackPlan {
        priority: false,
        attacker: unit,
        mode,
        target,
        target_plot: plot,
        defense,
    };
    let (combat, exchange) = simulate(state, plan, || COMBAT_FORECAST_ROLL);
    Some(Forecast::new(
        plan,
        combat,
        defense.visible_to(state, p),
        &exchange,
    ))
}
