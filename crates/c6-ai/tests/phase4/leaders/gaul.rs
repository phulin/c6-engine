use super::super::*;
use c6_core::{DistrictKind, ImprovementKind, TechKind};
use c6_rules::Leader;
use c6_sim::state::ProductionItem;
use c6_sim::{
    economy::construction::{can_produce, complete_item},
    progression::parks::appeal,
};

fn gaul(w: &mut WorldMut<'_>) -> CityId {
    let r = stock_rules();
    w.edit_player_facts(A, |p| {
        p.leader = Some(Leader::Ambiorix);
    });
    w.edit_player(A, |p| {
        let kind = r
            .leader(p.leader)
            .unwrap()
            .district(DistrictKind::IndustrialZone);
        p.unique_districts.insert(kind.index());
    });
    let city = found(w, A, 3);
    found(w, B, 16);
    w.claim_plot_for_city(city, plot(5));
    city
}

#[test]
fn oppidum_replaces_industry_and_grants_apprenticeship_on_completion() {
    let r = stock_rules();
    let kind = r
        .leader(Some(Leader::Ambiorix))
        .unwrap()
        .district(DistrictKind::IndustrialZone);
    let site = plot(5);
    let item = ProductionItem::District { kind, plot: site };
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = gaul(w);
        assert!(can_produce(r, w.state(), city, item).is_err());
        w.edit_player_facts(A, |p| {
            p.techs.insert(TechKind::IronWorking.index());
            p.techs.insert(TechKind::Writing.index());
        });
        for district in [kind, DistrictKind::Campus] {
            assert_eq!(
                can_produce(
                    r,
                    w.state(),
                    city,
                    ProductionItem::District {
                        kind: district,
                        plot: plot(4)
                    }
                ),
                Err("district cannot be adjacent to city center")
            );
        }
        assert!(can_produce(r, w.state(), city, item).is_ok());
        city
    });
    let before = appeal(r, sim.state(), plot(4));
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    )
    .unwrap();
    assert_eq!(appeal(r, sim.state(), plot(4)), before);
    assert!(
        !sim.state()
            .players()
            .get(A)
            .unwrap()
            .has_tech(TechKind::Apprenticeship)
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    complete_item(&mut w, city, item);
    assert_eq!(appeal(r, w.state(), plot(4)), before - 1);
    assert!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .has_tech(TechKind::Apprenticeship)
    );
    assert_eq!(
        can_produce(
            r,
            w.state(),
            city,
            ProductionItem::District {
                kind: DistrictKind::IndustrialZone,
                plot: plot(4)
            }
        ),
        Err("replaced by civilization unique")
    );
    let id = w.state().board().district(site).unwrap();
    assert_eq!(w.state().districts().get(id).unwrap().max_hp, 100);
    w.edit_district(id, |d| d.pillaged = true);
    assert_eq!(appeal(r, w.state(), plot(4)), before - 2);
}

#[test]
fn oppidum_counts_quarries_strategics_and_pairs_of_mines_separately() {
    let r = stock_rules();
    let kind = r
        .leader(Some(Leader::Ambiorix))
        .unwrap()
        .district(DistrictKind::IndustrialZone);
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = gaul(w);
        let site = plot(5);
        let adjacent =
            |s: &GameState| economy::district_adjacency_yields(r, s, kind, site).production;
        let quarry = w
            .state()
            .board()
            .geometry()
            .neighbor(site, c6_core::Direction::NorthEast)
            .unwrap();
        w.claim_plot_for_city(city, quarry);
        w.set_improvement(quarry, ImprovementKind::Quarry);
        w.set_improvement(plot(4), ImprovementKind::Mine);
        w.set_resource(plot(4), c6_core::ResourceKind::Iron);
        assert_eq!(adjacent(w.state()), 200);
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(TechKind::BronzeWorking.index())
        });
        assert_eq!(adjacent(w.state()), 400);
        assert_eq!(
            economy::yields::plot_yields(r, w.state(), plot(4), Some(A)).culture,
            100
        );
        w.set_improvement(plot(6), ImprovementKind::Mine);
        assert_eq!(adjacent(w.state()), 500);
        assert_eq!(
            economy::district_adjacency_yields(r, w.state(), DistrictKind::Campus, site).science,
            100
        );
        w.set_improvement_pillaged(plot(4), true);
        w.set_improvement_pillaged(quarry, true);
        assert_eq!(adjacent(w.state()), 300);
    });
}
