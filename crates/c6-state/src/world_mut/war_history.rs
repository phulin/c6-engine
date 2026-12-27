use super::{Delta, WorldMut};
use crate::diplomacy::CityReport;
use c6_core::{BitMask64, CityId, PlayerId};

impl WorldMut<'_> {
    pub fn change_war_score_q8(&mut self, a: PlayerId, b: PlayerId, delta: i32) {
        if a == b || delta == 0 {
            return;
        }
        self.state.diplomacy.change_war_score(a, b, delta);
        self.deltas.push(Delta::DiplomaticOpinionChanged { a, b });
    }

    /// Only the first district observation between activations refreshes
    /// the city's population, capital flags and expected yields. Wonders
    /// remain known after the tile returns to fog.
    pub fn observe_war_city(
        &mut self,
        observer: PlayerId,
        city: CityId,
        base: i32,
        wonders: BitMask64,
        activation: bool,
    ) {
        let reports = &mut self.state.diplomacy.city_reports;
        if let Some(old) = reports
            .iter_mut()
            .find(|r| r.observer == observer && r.city == city)
        {
            if !activation {
                return;
            }
            if old.base == base && wonders.0 & !old.wonders.0 == 0 {
                return;
            }
            old.wonders.0 |= wonders.0;
            old.base = base;
        } else {
            reports.push(CityReport {
                observer,
                city,
                base,
                wonders,
            });
        }
        self.deltas
            .push(Delta::ArmyReportsChanged { player: observer });
    }

    /// The combat signal runs after ownership transfer, once for each
    /// participant who knows the district's city. Both garrison destruction
    /// and a surviving hit use truncated Q8 rates (0.30 and 0.02).
    pub fn record_district_attack(&mut self, attacker: PlayerId, city: CityId, defeated: bool) {
        let Some(defender) = self.state.cities.get(city).map(|c| c.owner) else {
            return;
        };
        for (observer, opponent, sign) in [(attacker, defender, 1), (defender, attacker, -1)] {
            if let Some(report) = self
                .state
                .diplomacy
                .city_reports
                .iter()
                .find(|r| r.observer == observer && r.city == city)
            {
                let value = report.base + 80 * report.wonders.0.count_ones() as i32;
                self.change_war_score_q8(
                    observer,
                    opponent,
                    sign * value * if defeated { 76 } else { 5 },
                );
            }
        }
    }
}

#[test]
fn war_history_survives_matrix_growth_and_war_cause_changes() {
    use crate::diplomacy::{DiplomacyMatrix, WarCause};
    let mut relations = DiplomacyMatrix::new(2);
    let [a, b, c] = [0, 1, 2].map(PlayerId::new);
    relations.set_war(a, b, Some(WarCause::Formal), 0, 0);
    relations.change_war_score(a, b, 77);
    relations.change_war_score(b, a, -65);
    relations.ensure_player(c);
    relations.set_war(c, b, Some(WarCause::Formal), 1, 0);
    relations.set_war(a, b, Some(WarCause::Suzerain(c)), 1, 0);
    assert_eq!(relations.get(a, b).war_score_q8, 77);
    assert_eq!(relations.get(b, a).war_score_q8, -65);
    assert_eq!(relations.get(c, b).war_score_q8, 0);
    relations.set_war(a, b, None, 2, 0);
    assert!(relations.get(a, b).war_initialized);
    relations.set_war(b, a, Some(WarCause::Formal), 3, 0);
    assert_eq!(relations.get(a, b).war_score_q8, 0);
    assert_eq!(relations.get(b, a).war_score_q8, 0);
}
