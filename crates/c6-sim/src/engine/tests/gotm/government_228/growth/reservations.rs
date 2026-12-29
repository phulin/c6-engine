//! The city graph counts a district when its site is placed. Its first
//! activation locks a price even if subsequent production goes elsewhere.
use super::*;
use c6_core::DistrictKind;

pub(super) fn quote(d: &Value, s: &GameState, city: CityId, index: usize) {
    let row = &d["opening_sites"][index];
    assert_eq!(row[0], s.turn() + 1);
    let plot = PlotId::new(num(&row[1]));
    let district = s
        .districts()
        .get(s.board().district(plot).unwrap())
        .unwrap();
    assert_eq!(district.city, city);
    assert!(!district.completed);
    assert_eq!(row[2], district.construction_cost);
    assert_eq!(
        s.cities().get(city).unwrap().queue[0].cost,
        district.construction_cost * 100
    );
}

pub(super) fn reserve(
    d: &Value,
    w: &mut WorldMut<'_>,
    city: CityId,
    index: usize,
    kind: DistrictKind,
) {
    let row = &d["opening_sites"][index];
    let plot = PlotId::new(num(&row[1]));
    let item = ProductionItem::District { kind, plot };
    order(w, city, item);
    quote(d, w.state(), city, index);
    // Only the placement is known. Leave subsequent orders unmodeled.
    assert!(economy::queue::retain_orders(w, city, |o| o.item != item));
}

// The empire completed one district here. Only the Campus would give
// the third distinct specialty. Test that possibility on a branch.
pub(super) fn completion(d: &Value, s: &GameState, cities: &[CityId]) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    assert_eq!(d["graphs"]["TOTALDISTRICTSBUILT"][4][0], s.turn());
    let mut branch = s.clone();
    let mut log = DeltaLog::new();
    let mut w = branch.world_mut(&mut log);
    let capital = cities[0];
    let second = cities[1];
    let campus = PlotId::new(2742);
    let boosted = |s: &GameState| {
        s.players()
            .get(actor)
            .unwrap()
            .tech_boosts
            .contains(i.mathematics.index())
    };
    assert!(!boosted(s));
    let output =
        |s: &GameState, id| economy::opening_yields(&mut modifiers::YieldBatch::new(r, s), id);
    let rt = SimRuntime::rebuild(s);
    economy::complete_item(
        r,
        &mut w,
        &rt,
        second,
        ProductionItem::District {
            kind: i.campus,
            plot: campus,
        },
    );
    assert!(boosted(w.state()));
    let district = w
        .state()
        .districts()
        .get(s.board().district(campus).unwrap())
        .unwrap();
    assert!(district.completed);
    assert_eq!(district.construction_cost, 131);
    assert_eq!(
        output(w.state(), second).income.science - output(s, second).income.science,
        2 * 256
    );
    assert_eq!(
        output(w.state(), capital).food_q8 - output(s, capital).food_q8,
        256
    );
    assert_eq!(
        report(d, &d["cities"][1])["Science"]["79"],
        output(w.state(), second).income.science / 256
    );
}

#[test]
fn district_mathematics_eureka_and_completion_precede_the_new_road() {
    use c6_state::{Delta, delta::ResearchCompletion};
    let (r, i) = stock_rules();
    let (mut s, actor, city) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let finish = |w: &mut WorldMut<'_>, kind, plot| {
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, ProductionItem::District { kind, plot });
    };
    w.edit_city(city, |c| c.population = 7);
    finish(&mut w, i.commercial_hub, PlotId::new(39));
    finish(&mut w, i.government_plaza, PlotId::new(31));
    let site = PlotId::new(41);
    let t = r.tech(i.mathematics);
    let cost = crate::progression::scaled_research_cost(t.cost, t.era, w.state().world_era());
    let mut p = w.player_mut(actor).unwrap();
    p.insert_tech(i.writing);
    p.set_tech_progress_precise(
        i.mathematics.index(),
        i64::from(cost) * c6_state::income::CENT - c6_state::income::TICK,
    );
    order(
        &mut w,
        city,
        ProductionItem::District {
            kind: i.campus,
            plot: site,
        },
    );
    assert_eq!(w.state().board().route_tier(site), c6_core::RouteTier::None);
    assert!(
        !w.state()
            .players()
            .get(actor)
            .unwrap()
            .tech_boosts
            .contains(i.mathematics.index())
    );
    let mut events = DeltaLog::new();
    finish(&mut s.world_mut(&mut events), i.campus, site);
    assert_eq!(s.board().route_tier(site), c6_core::RouteTier::Ancient);
    let events = events.entries();
    let tech = events.iter().position(|e| matches!(e, Delta::ResearchCompleted(ResearchCompletion::Technology {tech,..}) if *tech==i.mathematics)).unwrap();
    let road = events
        .iter()
        .position(|e| matches!(e, Delta::PlotChanged {plot} if *plot==site))
        .unwrap();
    assert!(tech < road);
}
