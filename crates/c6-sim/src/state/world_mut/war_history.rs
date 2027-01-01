use super::WorldMut;
use crate::state::diplomacy::CityReport;
use c6_core::{BitMask64, CityId, PlayerId};

impl WorldMut<'_> {
    pub fn change_war_score_q8(&mut self, a: PlayerId, b: PlayerId, delta: i32) {
        if a == b || delta == 0 {
            return;
        }
        self.state.diplomacy.change_war_score(a, b, delta);
    }

    pub(crate) fn survey_war_cities(&mut self, actor: PlayerId) {
        let s = &mut *self.state;
        let known = &s.players.get(actor).unwrap().discovered;
        let row = &mut s.diplomacy.city_reports[actor.index()];
        for (id, base) in s.derived.war_survey(actor) {
            let Some(c) = s.cities.get(id) else { continue };
            let mut wonders = BitMask64::EMPTY;
            for &(_, plot) in &c.wonder_districts {
                if known.contains(plot.index())
                    && let Some(k) = s.board.wonder(plot)
                {
                    wonders.insert(k.index());
                }
            }
            observe(row, id, base, wonders);
        }
    }

    pub(crate) fn observe_war_city(
        &mut self,
        observer: PlayerId,
        city: CityId,
        base: i32,
        wonders: BitMask64,
    ) {
        observe(
            &mut self.state.diplomacy.city_reports[observer.index()],
            city,
            base,
            wonders,
        );
    }

    /// The combat signal runs after ownership transfer, once for each
    /// participant who knows the district's city. Both garrison destruction
    /// and a surviving hit use truncated Q8 rates (0.30 and 0.02).
    pub fn record_district_attack(&mut self, attacker: PlayerId, city: CityId, defeated: bool) {
        let Some(defender) = self.state.cities.get(city).map(|c| c.owner) else {
            return;
        };
        for (observer, opponent, sign) in [(attacker, defender, 1), (defender, attacker, -1)] {
            if let Some(Some(report)) =
                self.state.diplomacy.city_reports[observer.index()].get(city.index())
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

// Completed wonders on revealed plots remain known.
fn observe(row: &mut Vec<Option<CityReport>>, city: CityId, base: i32, wonders: BitMask64) {
    if row.len() <= city.index() {
        row.resize(city.index() + 1, None);
    }
    let report = row[city.index()].get_or_insert(CityReport { base, wonders });
    report.base = base;
    report.wonders.0 |= wonders.0;
}

#[test]
fn war_history_survives_matrix_growth_and_war_cause_changes() {
    use crate::state::diplomacy::{DiplomacyMatrix, WarCause};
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

#[test]
fn war_survey_waits_for_the_observer_and_counts_only_completed_wonders() {
    use crate::{SimRuntime, Simulator, lifecycle, state::WonderSite};
    use c6_core::{UnitKind, WonderKind};

    let mut state = Simulator::new_stock(Default::default()).unwrap().snapshot();
    let mut runtime = SimRuntime::setup();
    let mut w = state.world_mut(&mut runtime);
    let owner = PlayerId::new(0);
    let viewer = PlayerId::new(1);
    let settler = *w
        .players()
        .get(owner)
        .unwrap()
        .units
        .iter()
        .find(|&&u| w.unit(u).kind == UnitKind::Settler)
        .unwrap();
    let center = lifecycle::can_found_city(w.state(), owner, settler).unwrap();
    let city = lifecycle::apply_found_city(&mut w, owner, settler, center, String::new());
    let plot = *w
        .cities()
        .get(city)
        .unwrap()
        .territory
        .iter()
        .find(|&&p| p != center)
        .unwrap();
    w.clear_discovered(viewer);
    w.set_plot_discovered(viewer, plot, true);
    let kind = WonderKind::Pyramids;
    w.place_wonder_site(WonderSite {
        kind,
        plot,
        city,
        connections: [None; 2],
    });
    w.survey_war_cities(viewer);
    let report = |w: &WorldMut<'_>| {
        let r = w.state.diplomacy.city_reports[viewer.index()][city.index()]
            .as_ref()
            .unwrap();
        (r.base, r.wonders.contains(kind.index()))
    };
    let old = report(&w);
    assert!(!old.1);
    w.complete_wonder(kind, city, plot);
    w.set_city_population(city, 6);
    w.survey_war_cities(owner);
    assert_eq!(report(&w), old);
    w.survey_war_cities(viewer);
    let new = report(&w);
    assert!(new.0 > old.0 && new.1);
    w.destroy_wonder(plot);
    w.set_city_population(city, 12);
    w.survey_war_cities(viewer);
    assert_eq!(report(&w), new);
}
