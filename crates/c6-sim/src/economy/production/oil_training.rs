//! GOTM 222 supplies unit types and well locations, not the active army or orders.
use crate::{SimRuntime, economy, lifecycle, traits, world};
use c6_core::{PlayerId, PlotId};
use c6_rules::{Leader, MilitaryFormation, Terrain, stock_rules};
use c6_state::{Board, DeltaLog, GameState, Player, PlayerKind, ProductionItem, ProductionOrder};

fn shaka_city(w: &mut c6_state::WorldMut<'_>, center: PlotId) -> (PlayerId, c6_core::CityId) {
    let (r, ids) = stock_rules();
    let owner = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        74 * 46,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        ids.chiefdom,
    ));
    traits::initialize(r, w, owner, r.leader(Some(Leader::Shaka)).unwrap());
    let settler = world::spawn_unit(r, w, owner, ids.settler, center, None);
    let city = lifecycle::apply_found_city(r, ids, w, owner, settler, center, String::new());
    (owner, city)
}

#[test]
fn uninvested_units_pay_even_on_zero_production_updates() {
    let (r, ids) = stock_rules();
    for key in ["artillery", "tank"] {
        let def = r.units.iter().find(|u| u.key == key).unwrap();
        let board = Board::new(74, 46, true, Terrain::Grassland);
        let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let center = PlotId::new(1064);
        let (owner, city) = shaka_city(&mut w, center);
        let well = PlotId::new(1140);
        let oil = ids.oil;
        w.claim_plot_for_city(city, well);
        w.set_resource(well, oil);
        w.set_improvement(well, r.resource(oil).improvement);
        let mut p = w.player_mut(owner).unwrap();
        p.insert_tech(r.resource(oil).reveal_tech.unwrap());
        p.insert_tech(def.prereq_tech.unwrap());
        economy::stockpile::collect_strategic_resources(r, &mut w, owner);
        let stock = |s: &GameState| s.players().get(owner).unwrap().strategic_amount(oil);
        assert_eq!(stock(w.state()), 3);
        let item = ProductionItem::Unit(def.kind);
        economy::can_produce(r, w.state(), city, item).unwrap();
        economy::queue::place_order(
            r,
            &mut w,
            city,
            ProductionOrder {
                item,
                cost: def.cost * 100,
                progress: 0,
                fraction: 0,
            },
            false,
        );
        assert_eq!(
            economy::stockpile::available(w.state().players().get(owner).unwrap(), oil),
            2
        );
        let rt = SimRuntime::rebuild(w.state());
        // Two zero credits, the first positive credit, then an invested order.
        for (gain, remaining, paid) in [(0, 2, 1), (0, 1, 2), (100, 0, 3), (100, 0, 3)] {
            assert_eq!(economy::credit_production(r, &mut w, &rt, city, gain), None);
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
            world::spawn_unit(r, &mut w, owner, kind, PlotId::new(plot), None)
        });
        w.edit_unit(troops[0], |u| u.formation = MilitaryFormation::Army);
        economy::stockpile::collect_strategic_resources(r, &mut w, owner);
        for (remaining, penalty, paid) in [(1, 0, 5), (0, 10, 6)] {
            economy::power::military_upkeep(r, &mut w, owner);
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
    let (r, ids) = stock_rules();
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
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let (owner, city) = shaka_city(&mut w, PlotId::new(1235));
        let leader = r.leader(Some(Leader::Shaka)).unwrap();
        let plot = PlotId::new(1307);
        w.claim_plot_for_city(city, plot);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::District {
                kind: leader.district(ids.encampment),
                plot,
            },
        );
        let academy = r
            .buildings
            .iter()
            .find(|b| b.key == "military_academy")
            .unwrap()
            .kind;
        w.add_city_building(city, academy);
        let mut p = w.player_mut(owner).unwrap();
        for civic in leader.formation_unlocks.unwrap().1 {
            p.insert_civic(civic);
        }
        for def in [trebuchet, unit("bombard")] {
            p.insert_tech(def.prereq_tech.unwrap());
        }
        p.strategic_stock_mut()[ids.oil.index()] = oil;
        let initial = ProductionItem::Formation {
            kind: trebuchet.kind,
            rank,
        };
        let target = ProductionItem::Formation {
            kind: artillery.kind,
            rank,
        };
        let queue = |w: &mut c6_state::WorldMut<'_>, item, append| {
            economy::can_produce(r, w.state(), city, item).unwrap();
            let cost = economy::city_production_cost_hundredths(
                r,
                w.state(),
                w.state().cities().get(city).unwrap(),
                item,
            );
            economy::queue::place_order(
                r,
                w,
                city,
                ProductionOrder {
                    item,
                    cost,
                    progress: 0,
                    fraction: 0,
                },
                append,
            );
        };
        // No Niter. Steel makes the Trebuchet obsolete and the unlocked chain skips Bombard.
        queue(&mut w, initial, false);
        let rt = SimRuntime::rebuild(w.state());
        assert_eq!(economy::credit_production(r, &mut w, &rt, city, 700), None);
        let tank = unit("tank");
        let next = ProductionItem::Unit(tank.kind);
        if waiting {
            w.player_mut(owner)
                .unwrap()
                .insert_tech(tank.prereq_tech.unwrap());
            queue(&mut w, next, true);
            assert_eq!(
                economy::stockpile::available(w.state().players().get(owner).unwrap(), ids.oil),
                oil
            );
        }
        w.player_mut(owner)
            .unwrap()
            .insert_tech(artillery.prereq_tech.unwrap());
        assert_eq!(economy::credit_production(r, &mut w, &rt, city, 200), None);
        let c = w.state().cities().get(city).unwrap();
        if oil > 0 {
            assert_eq!(
                (c.suspended[0].item, c.suspended[0].progress),
                (initial, -200)
            );
        }
        if waiting {
            let p = w.state().players().get(owner).unwrap();
            assert_eq!(p.strategic_amount(ids.oil), (oil - required).max(0));
            assert_eq!(
                economy::stockpile::available(p, ids.oil),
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
                    economy::credit_production(r, &mut w, &rt, city, 1500);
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
                    economy::credit_production(r, &mut w, &rt, city, remaining),
                    Some(target)
                );
                let c = w.state().cities().get(city).unwrap();
                assert_eq!(c.active_order().map(|o| o.item), (oil == 4).then_some(next));
                assert_eq!(
                    economy::stockpile::available(w.state().players().get(owner).unwrap(), ids.oil),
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
        assert_eq!(economy::credit_production(r, &mut w, &rt, city, 100), None);
        let p = w.state().players().get(owner).unwrap();
        assert_eq!(p.strategic_amount(ids.oil), 0);
        assert_eq!(economy::stockpile::available(p, ids.oil), 0);
        assert_eq!(w.state().climate().unit_emissions, required * 980);
    }
}
