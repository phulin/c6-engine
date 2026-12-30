//! Compare resolved damage separately from pre-order strength forecasts.
use c6_core::{CityId, PlotId, UnitId};
use c6_rules::AttackMode;
use c6_sim::state::{PlayerKind, UnitInstance};
use c6_sim::{CombatOrder, Command, GameEvent, Simulator, combat};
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

fn center_slot(sim: &Simulator, city: CityId) -> usize {
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    let center = s.board().district(c.plot).unwrap();
    s.players()
        .get(c.owner)
        .unwrap()
        .district_slot(center)
        .unwrap()
}

/// Match XP2's district damage counters after the world turn, including
/// the last hit date which persists even after full garrison recovery.
pub(super) fn centers(sim: &Simulator) -> Vec<Value> {
    let s = sim.state();
    let mut sites = Vec::new();
    for (owner, p) in s
        .players()
        .iter()
        .filter(|(_, p)| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
    {
        for id in p.districts_in_slot_order() {
            let d = s.districts().get(id).unwrap();
            let c = s.cities().get(d.city).unwrap();
            if d.plot == c.plot {
                sites.push(json!([
                    owner.index(),
                    center_slot(sim, c.id),
                    c.plot.index(),
                    c.max_hp - c.hp,
                    c.outer_max_hp - c.outer_hp,
                    d.last_damage_turn
                ]));
            }
        }
    }
    sites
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
                c6_sim::World::from_parts(sim.rules(), s, sim.runtime()),
                s.active_player(),
                attacker,
                mode,
                plot,
            )
        {
            let forecast = combat::forecast_attack(
                c6_sim::World::from_parts(sim.rules(), s, sim.runtime()),
                plan,
            );
            let defense = if mode == AttackMode::Theological {
                mode
            } else {
                AttackMode::Melee
            };
            let defender = match plan.target {
                combat::CombatTarget::Unit(id) => {
                    participant(sim, id, forecast.defender_strength, defense)
                }
                combat::CombatTarget::City(id) => {
                    let city = s.cities().get(id).unwrap();
                    let (_, base) = combat::observed_defense(
                        c6_sim::World::from_parts(sim.rules(), s, sim.runtime()),
                        s.active_player(),
                        plot,
                    )
                    .unwrap();
                    // Linux XP2 emits UNKNOWN for a city-center defender.
                    json!([
                        city.owner.index(),
                        center_slot(sim, id),
                        "UNKNOWN",
                        base,
                        forecast.defender_strength - base
                    ])
                }
                _ => return report,
            };
            report.actors = Some((
                attacker,
                plot,
                participant(sim, attacker, forecast.attacker_strength, mode),
                defender,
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

#[test]
fn capital_damage_uses_owner_local_district_slots_and_persistent_hit_date() {
    let sim = super::duel();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for owner in [0, 1].map(c6_core::PlayerId::new) {
        let settler = w.state().players().get(owner).unwrap().units[0];
        let site =
            c6_sim::lifecycle::can_found_city(sim.rules(), w.state(), owner, settler).unwrap();
        c6_sim::lifecycle::apply_found_city(
            sim.stock_ids(),
            &mut w,
            owner,
            settler,
            site,
            String::new(),
        );
    }
    let plot = PlotId::new(741);
    let (city, _) = w.state().city_at_plot(plot).unwrap();
    let center = w.state().board().district(plot).unwrap();
    w.edit_city(city, |c| c.hp -= 14);
    w.edit_district(center, |d| d.last_damage_turn = Some(9));
    let sim = Simulator::from_snapshot(s);
    assert_eq!(
        centers(&sim),
        [json!([0, 0, 741, 14, 0, 9]), json!([1, 0, 494, 0, 0, null])]
    );
}
