//! Compare resolved damage separately from pre-order strength forecasts.
use c6_core::{PlotId, UnitId};
use c6_rules::AttackMode;
use c6_sim::{CombatOrder, Command, GameEvent, Simulator, combat};
use c6_state::{PlayerKind, UnitInstance};
use serde_json::{Value, json};

fn participant(sim: &Simulator, id: UnitId, strength: i32, mode: AttackMode) -> Value {
    let s = sim.state();
    let unit = s.units().get(id).unwrap();
    let def = sim.rules().unit(unit.kind);
    let p = s.players().get(unit.owner).unwrap();
    let owner = match p.kind {
        PlayerKind::Barbarian => 63,
        PlayerKind::FreeCities => 62,
        _ => unit.owner.index(),
    };
    let mut start = 0;
    let slot = loop {
        let (slot, member) = p.next_unit_instance(start).unwrap();
        if member == UnitInstance::Unit(id) {
            break slot;
        }
        start = slot + 1;
    };
    let base = match mode {
        AttackMode::Melee => def.melee,
        AttackMode::Ranged => def.ranged,
        AttackMode::Bombard => def.bombard,
        AttackMode::Theological => def.religious_strength,
    };
    json!([
        owner,
        slot,
        format!("UNIT_{}", def.key.to_ascii_uppercase()),
        base,
        strength - i32::from(base)
    ])
}

pub(super) struct Exchange {
    turn: u32,
    actors: Option<(UnitId, PlotId, Value, Value)>,
}

impl Exchange {
    pub(super) fn before(sim: &Simulator, cmd: &Command) -> Self {
        let s = sim.state();
        let mut report = Self {
            turn: s.turn(),
            actors: None,
        };
        if let Command::Combat(CombatOrder::Attack {
            attacker,
            mode,
            plot,
        }) = *cmd
            && let Ok(plan) = combat::prepare_unit_attack(
                sim.rules(),
                s,
                sim.runtime(),
                s.active_player(),
                attacker,
                mode,
                plot,
            )
            && let combat::CombatTarget::Unit(defender) = plan.target
        {
            let forecast = combat::forecast_attack(sim.rules(), s, sim.runtime(), plan);
            let defense = if mode == AttackMode::Theological {
                mode
            } else {
                AttackMode::Melee
            };
            report.actors = Some((
                attacker,
                plot,
                participant(sim, attacker, forecast.attacker_strength, mode),
                participant(sim, defender, forecast.defender_strength, defense),
            ));
        }
        report
    }

    pub(super) fn after(self, events: &[GameEvent]) {
        for event in events {
            if let GameEvent::CombatResolved {
                attacker,
                target_plot,
                attacker_damage,
                defender_damage,
                ..
            } = event
            {
                // An unexpected combat must remain visible even if no direct
                // unit attack forecast was available (e.g. a district strike).
                let actors = self
                    .actors
                    .as_ref()
                    .filter(|(id, plot, ..)| id == attacker && plot == target_plot)
                    .map(|(_, _, a, d)| [a, d]);
                println!(
                    "C6_COMBAT {}",
                    json!({"turn":self.turn,"actors":actors,
                    "plot":target_plot.index(),"damage":[attacker_damage,defender_damage]})
                );
            }
        }
    }
}
