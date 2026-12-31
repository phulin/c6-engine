//! XP2 reactor accidents. Each severity visits reactors in construction order.
use crate::WorldMut;
use crate::state::{GameState, disasters::Occurrence};
use c6_rules::disasters::{Effect, Severity, Source, accident_damage, accident_weight};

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

pub(super) fn trigger(w: &mut WorldMut<'_>, event: Candidate) -> Occurrence {
    let reactor = w.state().climate().disasters.reactors[event.site];
    let p = reactor.plot;
    let turn = w.state().turn();
    w.record_reactor_accident(event.site, turn);
    let mut record = Occurrence::new(turn, Source::NuclearAccident, event.severity, p);
    let mut impact = super::damage::Impact::default();
    for &(effect, chance) in accident_damage(event.severity) {
        if let Some(d) = w
            .board()
            .district(p)
            .and_then(|id| w.state().districts().get(id))
            && d.kind != c6_core::DistrictKind::CityCenter
        {
            crate::progression::government::pillage_building(w, d.city, reactor.building);
        }
        if w.draw_gameplay(100) >= chance {
            continue;
        }
        match effect {
            Effect::Fallout(duration) => {
                if duration > w.state().fallout(p) {
                    w.set_fallout(p, duration);
                }
            }
            // DestroySpecifiedBuilding requires a city center. A reactor's
            // industrial zone cannot satisfy that test, but the row rolls.
            Effect::DestroySpecifiedBuilding => {}
            _ => super::damage::apply(w, p, effect, 20, &mut record, &mut impact),
        }
    }
    impact.report(w, &mut record);
    w.add_disaster_history(record);
    record
}
