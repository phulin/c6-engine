//! GOTM 222 supplies unit types and well locations, not the active army or orders.
use crate::state::{Board, GameState, Player, PlayerKind, ProductionItem, ProductionOrder};
use crate::{economy, lifecycle, traits, world};
use c6_core::ResourceKind;
use c6_core::{PlayerId, PlotId};
use c6_rules::{Leader, MilitaryFormation, Terrain, stock_rules};

fn shaka_city(w: &mut crate::WorldMut<'_>, center: PlotId) -> (PlayerId, c6_core::CityId) {
    let r = stock_rules();
    let owner = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        74 * 46,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ));
    traits::initialize(w, owner, r.leader(Some(Leader::Shaka)).unwrap());
    let settler = world::spawn_unit(w, owner, c6_core::UnitKind::Settler, center, None);
    let city = lifecycle::apply_found_city(w, owner, settler, center, String::new());
    (owner, city)
}

#[test]
fn uninvested_units_pay_even_on_zero_production_updates() {
    let r = stock_rules();
    for key in ["artillery", "tank"] {
        let def = r.units.iter().find(|u| u.key == key).unwrap();
        let board = Board::new(74, 46, true, Terrain::Grassland);
        let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let center = PlotId::new(1064);
        let (owner, city) = shaka_city(&mut w, center);
        let well = PlotId::new(1140);
        let oil = ResourceKind::Oil;
        w.claim_plot_for_city(city, well);
        w.set_resource(well, oil);
        w.set_improvement(well, r.resource(oil).improvement);
        w.edit_player(owner, |p| {
            p.setup_facts()
                .techs
                .insert(r.resource(oil).reveal_tech.unwrap().index());
            p.setup_facts()
                .techs
                .insert(def.prereq_tech.unwrap().index());
        });
        economy::stockpile::collect_strategic_resources(&mut w, owner);
        let stock = |s: &GameState| s.players().get(owner).unwrap().strategic_amount(oil);
        assert_eq!(stock(w.state()), 3);
        let item = ProductionItem::Unit(def.kind);
        economy::can_produce(r, w.state(), city, item).unwrap();
        economy::queue::place_request(
            &mut w,
            city,
            ProductionOrder {
                item,
                cost: def.cost * 100,
                progress: 0,
                fraction: 0,
            },
            false,
            None,
        );
        assert_eq!(
            economy::stockpile::available(w.state().players().get(owner).unwrap(), oil),
            2
        );
        // Two zero credits, the first positive credit, then an invested order.
        for (gain, remaining, paid) in [(0, 2, 1), (0, 1, 2), (100, 0, 3), (100, 0, 3)] {
            assert_eq!(economy::credit_production(&mut w, city, gain), None);
            let s = w.state();
            assert_eq!(stock(s), remaining);
            assert_eq!(
                economy::stockpile::available(s.players().get(owner).unwrap(), oil),
                remaining
            );
            assert_eq!(s.climate().unit_emissions, paid * 980);
            assert_eq!(
                s.climate()
                    .account(owner)
                    .unwrap()
                    .co2(r, s.game_speed(), false),
                if paid == 1 { 0 } else { 1 }
            );
        }
        // Only the fielded army and single unit need fuel. A second well
        // collection supplies both and leaves one Oil in stock.
        let troops = [("artillery", 1065), ("tank", 1063)].map(|(name, plot)| {
            let kind = r.units.iter().find(|u| u.key == name).unwrap().kind;
            world::spawn_unit(&mut w, owner, kind, PlotId::new(plot), None)
        });
        w.edit_unit(troops[0], |u| u.formation = MilitaryFormation::Army);
        economy::stockpile::collect_strategic_resources(&mut w, owner);
        for (remaining, penalty, paid) in [(1, 0, 5), (0, 10, 6)] {
            economy::power::military_upkeep(&mut w, owner);
            assert_eq!(stock(w.state()), remaining);
            assert_eq!(w.state().climate().unit_emissions, paid * 980);
            for id in troops {
                assert_eq!(w.state().units().get(id).unwrap().fuel_penalty, penalty);
            }
        }
    }
}

#[test]
fn steel_replaces_obsolete_siege_formations_even_if_the_rank_cannot_reserve_oil() {
    use MilitaryFormation::{Army, Corps};
    let r = stock_rules();
    let unit = |key| r.units.iter().find(|u| u.key == key).unwrap();
    let trebuchet = unit("trebuchet");
    let artillery = unit("artillery");
    for (rank, oil, required, waiting) in [
        (Army, 0, 2, false),
        (Army, 1, 2, false),
        (Army, 2, 2, false),
        (Corps, 1, 1, false),
        (Army, 1, 2, true),
        (Army, 2, 2, true),
        (Army, 3, 2, true),
        (Army, 4, 2, true),
    ] {
        let board = Board::new(74, 46, true, Terrain::Grassland);
        let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let (owner, city) = shaka_city(&mut w, PlotId::new(1235));
        let leader = r.leader(Some(Leader::Shaka)).unwrap();
        let plot = PlotId::new(1307);
        w.claim_plot_for_city(city, plot);
        economy::complete_item(
            &mut w,
            city,
            ProductionItem::District {
                kind: leader.district(c6_core::DistrictKind::Encampment),
                plot,
            },
        );
        let academy = r
            .available_buildings()
            .find(|b| b.key == "military_academy")
            .unwrap()
            .kind;
        w.add_city_building(city, academy);
        w.edit_player(owner, |p| {
            for civic in leader.formation_unlocks.unwrap().1 {
                p.setup_facts().civics.insert(civic.index());
            }
            for def in [trebuchet, unit("bombard")] {
                p.setup_facts()
                    .techs
                    .insert(def.prereq_tech.unwrap().index());
            }
            p.strategic_stock[ResourceKind::Oil.index()] = oil;
        });
        let initial = ProductionItem::Formation {
            kind: trebuchet.kind,
            rank,
        };
        let target = ProductionItem::Formation {
            kind: artillery.kind,
            rank,
        };
        let queue = |w: &mut crate::WorldMut<'_>, item, append| {
            economy::can_produce(r, w.state(), city, item).unwrap();
            let cost = economy::city_production_cost_hundredths(
                r,
                w.state(),
                w.state().cities().get(city).unwrap(),
                item,
            );
            economy::queue::place_request(
                w,
                city,
                ProductionOrder {
                    item,
                    cost,
                    progress: 0,
                    fraction: 0,
                },
                append,
                None,
            );
        };
        // No Niter. Steel makes the Trebuchet obsolete and the unlocked chain skips Bombard.
        queue(&mut w, initial, false);
        assert_eq!(economy::credit_production(&mut w, city, 700), None);
        let tank = unit("tank");
        let next = ProductionItem::Unit(tank.kind);
        if waiting {
            w.edit_player_facts(owner, |facts| {
                facts.techs.insert(tank.prereq_tech.unwrap().index())
            });
            queue(&mut w, next, true);
            assert_eq!(
                economy::stockpile::available(
                    w.state().players().get(owner).unwrap(),
                    ResourceKind::Oil
                ),
                oil
            );
        }
        w.edit_player_facts(owner, |facts| {
            facts.techs.insert(artillery.prereq_tech.unwrap().index())
        });
        assert_eq!(economy::credit_production(&mut w, city, 200), None);
        let c = w.state().cities().get(city).unwrap();
        if oil > 0 {
            assert_eq!(
                (c.suspended[0].item, c.suspended[0].progress),
                (initial, -200)
            );
        }
        if waiting {
            let p = w.state().players().get(owner).unwrap();
            assert_eq!(
                p.strategic_amount(ResourceKind::Oil),
                (oil - required).max(0)
            );
            assert_eq!(
                economy::stockpile::available(p, ResourceKind::Oil),
                (oil - required - 1).max(0)
            );
            assert_eq!(w.state().climate().unit_emissions, required * 980);
            if oil <= required {
                // The Tank gets a second front check before the Army pays.
                assert_eq!(c.suspended.len(), 2);
                assert_eq!(
                    (c.suspended[1].item, c.suspended[1].progress),
                    (target, 900)
                );
                assert_eq!(c.queue.len(), usize::from(oil == 2));
                if oil == 2 {
                    assert_eq!((c.queue[0].item, c.queue[0].progress), (next, 0));
                    // Reuse the T176 integer sample as a controlled credit.
                    economy::credit_production(&mut w, city, 1500);
                    assert_eq!(
                        w.state().cities().get(city).unwrap().queue[0].progress,
                        1500
                    );
                    assert_eq!(w.state().climate().unit_emissions, 3 * 980);
                }
            } else {
                assert_eq!(c.queue.len(), 2);
                assert_eq!((c.queue[0].item, c.queue[0].progress), (target, 900));
                assert_eq!(c.queue[1].item, next);
                let remaining = c.queue[0].cost - 900;
                assert_eq!(
                    economy::credit_production(&mut w, city, remaining),
                    Some(target)
                );
                let c = w.state().cities().get(city).unwrap();
                assert_eq!(c.active_order().map(|o| o.item), (oil == 4).then_some(next));
                assert_eq!(
                    economy::stockpile::available(
                        w.state().players().get(owner).unwrap(),
                        ResourceKind::Oil
                    ),
                    0
                );
                assert_eq!(w.state().climate().unit_emissions, required * 980);
            }
            continue;
        }
        if oil == 0 {
            let active = c.active_order().unwrap();
            assert_eq!((active.item, active.progress), (initial, 700));
            assert_eq!(w.state().climate().unit_emissions, 0);
            continue;
        }
        if oil < required {
            assert!(c.active_order().is_none());
            assert_eq!(c.suspended.len(), 2);
            assert_eq!(
                (c.suspended[1].item, c.suspended[1].progress),
                (target, 900)
            );
            queue(&mut w, target, false);
        }
        let active = w
            .state()
            .cities()
            .get(city)
            .unwrap()
            .active_order()
            .unwrap();
        assert_eq!((active.item, active.progress), (target, 900));
        assert_eq!(economy::credit_production(&mut w, city, 100), None);
        let p = w.state().players().get(owner).unwrap();
        assert_eq!(p.strategic_amount(ResourceKind::Oil), 0);
        assert_eq!(economy::stockpile::available(p, ResourceKind::Oil), 0);
        assert_eq!(w.state().climate().unit_emissions, required * 980);
    }
}
