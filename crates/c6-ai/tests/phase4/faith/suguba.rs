use super::*;
use c6_core::{BuildingKind, DistrictKind, TechKind, UnitKind};
use c6_sim::state::ProductionItem::Unit as Train;

fn mali(w: &mut WorldMut<'_>) -> CityId {
    let r = stock_rules();
    let leader = Some(Leader::MansaMusa);
    let kind = r
        .leader(leader)
        .unwrap()
        .district(DistrictKind::CommercialHub);
    let p = w.player_facts_mut(A).unwrap();
    p.leader = leader;
    let p = w.player_mut(A).unwrap();
    p.unique_districts.insert(kind.index());
    let p = w.player_facts_mut(A).unwrap();
    p.techs.insert(TechKind::Currency.index());
    let p = w.player_mut(A).unwrap();
    p.set_faith(19_000);
    let city = found(w, A, 2);
    found(w, B, 18);
    economy::complete_item(
        w,
        city,
        District {
            kind,
            plot: plot(3),
        },
    );
    city
}

// GOTM 226 submission 785829 has a Market in each of Mali's 13 finished
// Sugubas. Isolate the pre-Market quote without assuming a payment method.
#[test]
fn market_needs_no_religion_and_discounts_both_currencies() {
    let (mut sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| (mali(w), found(w, A, 9)));
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        v.purchase_cost(
            city,
            Building(BuildingKind::Market),
            c6_sim::economy::Currency::Gold
        ),
        Some(38_000)
    );
    assert_eq!(
        v.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Building(BuildingKind::Market),
            c6_sim::economy::Currency::Faith
        ),
        Some(19_000)
    );
    assert_eq!(
        v.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Building(BuildingKind::Monument),
            c6_sim::economy::Currency::Faith
        ),
        None
    );
    assert_eq!(
        v.purchase_cost(
            city,
            Train(UnitKind::Warrior),
            c6_sim::economy::Currency::Gold
        ),
        Some(12_500)
    );
    assert_eq!(
        v.purchase_cost(
            city,
            Train(UnitKind::Builder),
            c6_sim::economy::Currency::Gold
        ),
        Some(16_000)
    );
    assert_eq!(
        v.purchase_cost(
            other,
            Train(UnitKind::Builder),
            c6_sim::economy::Currency::Gold
        ),
        Some(20_000)
    );
    let mut snapshot = sim.snapshot();
    let district = snapshot.board().district(plot(3)).unwrap();
    snapshot
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_district(district, |d| d.pillaged = true);
    let damaged = Simulator::from_snapshot(snapshot);
    let v = PlayerView::from_simulator(&damaged, A).unwrap();
    assert_eq!(
        v.purchase_cost(
            city,
            Train(UnitKind::Builder),
            c6_sim::economy::Currency::Gold
        ),
        Some(20_000)
    );
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city,
            item: c6_sim::state::ProductionItem::Building(BuildingKind::Market),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().faith, 0);
    assert!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .has_operating_building(BuildingKind::Market)
    );
}

#[test]
fn district_discount_adds_to_government_before_rounding() {
    let r = stock_rules();
    for (promotion, government, multiplier) in [
        (Title::DivineArchitect, "theocracy", 2),
        (Title::Contractor, "democracy", 4),
    ] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = mali(w);
            w.edit_city(city, |c| c.population = 4);
            w.player_facts_mut(A)
                .unwrap()
                .techs
                .insert(TechKind::Writing.index());
            set_gov(w, government);
            title(w, city, promotion, 5);
            city
        });
        let item = District {
            kind: DistrictKind::Campus,
            plot: plot(1),
        };
        let base = economy::production_cost_hundredths(r, sim.state(), A, item) / 100;
        let expected = i64::from(base) * multiplier * 65 / 100 / 5 * 500;
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let cost = if promotion == Title::DivineArchitect {
            v.purchase_cost(
                city,
                c6_sim::state::ProductionItem::District {
                    kind: DistrictKind::Campus,
                    plot: plot(1),
                },
                c6_sim::economy::Currency::Faith,
            )
        } else {
            v.purchase_cost(city, item, c6_sim::economy::Currency::Gold)
        };
        assert_eq!(cost, Some(expected));
    }
}
