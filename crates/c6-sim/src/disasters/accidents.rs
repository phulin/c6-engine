//! XP2 reactor accidents. Each severity visits reactors in construction order.
use c6_rules::{
    CompiledRules,
    disasters::{Effect, Severity, Source, accident_damage, accident_weight},
};
use c6_state::{GameState, WorldMut, disasters::Occurrence};

pub(super) struct Candidate {
    pub weight: u32,
    site: usize,
    severity: Severity,
}

pub(super) fn candidates(s: &GameState) -> Vec<Candidate> {
    let d = &s.climate().disasters;
    let mut risks = Vec::new();
    for severity in [Severity::Minor, Severity::Major, Severity::Extreme] {
        for (site, reactor) in d.reactors.iter().enumerate() {
            if let Some(weight) =
                accident_weight(d.intensity, severity, reactor.age, s.game_speed())
                && s.cities()
                    .get(reactor.city)
                    .is_some_and(|c| c.has_operating_building(reactor.building))
            {
                risks.push(Candidate {
                    weight,
                    site,
                    severity,
                });
            }
        }
    }
    risks
}

pub(super) fn trigger(r: &CompiledRules, w: &mut WorldMut<'_>, event: Candidate) -> Occurrence {
    let reactor = w.state().climate().disasters.reactors[event.site];
    let p = reactor.plot;
    let turn = w.state().turn();
    w.edit_climate(|c| c.disasters.reactors[event.site].last_accident_turn = Some(turn));
    let mut record = Occurrence::new(turn, Source::NuclearAccident, event.severity, p);
    // All three stock accidents inherit Hexes = 0. The reactor itself
    // is disabled before the first roll, bypassing governor protection.
    w.pillage_building(reactor.city, reactor.building);
    let mut impact = super::damage::Impact::default();
    for &(effect, chance) in accident_damage(event.severity) {
        if w.gameplay_rng().below(100) >= chance {
            continue;
        }
        match effect {
            Effect::Fallout(duration) => {
                // Fallout::DoTurn follows RandomEvents in this same round.
                // Existing radiation already decayed with our turn counter.
                let remaining = duration - 1;
                if remaining > w.state().fallout(p) {
                    w.set_fallout(p, remaining);
                }
            }
            // DestroySpecifiedBuilding requires a city center. A reactor's
            // industrial zone cannot satisfy that test, but the row rolls.
            Effect::DestroySpecifiedBuilding => {}
            _ => super::damage::apply(r, w, p, effect, 20, &mut record, &mut impact),
        }
    }
    impact.report(w, record.source, record.severity);
    crate::economy::reassign_citizens(r, w, reactor.city);
    w.edit_climate(|c| c.disasters.history.push(record));
    record
}
