//! Classical controls for the Indonesia opening.
use super::*;
use c6_core::CityId;
use c6_rules::{CompiledRules, StockIds};
use c6_state::{MomentKey, WorldMut};
const A: PlayerId = PlayerId::new(0);

pub(super) fn evidence(pair: &Value) {
    // The roster orders surviving acquisitions. Exact dates remain controls.
    assert_eq!(
        pair["first_improvements"],
        serde_json::json!([
            3732, 3735, 3564, 3565, 3816, 3568, 3901, 3654, 3815, 3993, 3647, 3484, 3152
        ])
    );
    assert_eq!(
        pair["harbors"],
        serde_json::json!([
            [61, 3570, "DISTRICT_HARBOR"],
            [65, 3817, "DISTRICT_HARBOR"],
            [70, 3570, "BUILDING_LIGHTHOUSE"],
            [73, 3817, "BUILDING_LIGHTHOUSE"],
            [74, 3403, "DISTRICT_HARBOR"],
            [74, 3741, "DISTRICT_HARBOR"],
            [82, 3403, "BUILDING_LIGHTHOUSE"],
            [84, 3741, "BUILDING_LIGHTHOUSE"]
        ])
    );
    assert_eq!(
        pair["early_deals"],
        serde_json::json!([[48, 1], [51, 1], [63, 5], [63, 5], [63, 1], [63, 1]])
    );
}

pub(super) fn ship(r: &CompiledRules, i: StockIds, w: &mut WorldMut<'_>, city: CityId) {
    let price = economy::faith_purchase_cost_hundredths(r, w.state(), city, i.galley).unwrap();
    let faith = w.state().players().get(A).unwrap().faith_precise();
    assert!(faith >= price * 64, "{faith} {price}");
    let rt = SimRuntime::rebuild(w.state());
    economy::purchases::purchase_with_payment(
        r,
        w,
        &rt,
        city,
        ProductionItem::Unit(i.galley),
        |w| {
            w.player_mut(A)
                .unwrap()
                .set_faith_precise(faith - price * 64)
        },
    );
}

pub(super) fn plaza(i: StockIds) -> ProductionItem {
    ProductionItem::District {
        kind: i.government_plaza,
        plot: PlotId::new(3734),
    }
}

pub(super) fn reserve(
    r: &CompiledRules,
    i: StockIds,
    w: &mut WorldMut<'_>,
    city: CityId,
    third: CityId,
) -> UnitId {
    pause(r, w, city, plaza(i));
    order(w, third, harbor(i, 3741));
    let item = ProductionItem::Unit(i.builder);
    buy(r, w, third, item, 24500);
    *w.state().players().get(A).unwrap().units.last().unwrap()
}

pub(super) fn harbor(i: StockIds, x: u32) -> ProductionItem {
    ProductionItem::District {
        kind: i.harbor,
        plot: PlotId::new(x),
    }
}

pub(super) fn pause(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    placement: ProductionItem,
) {
    let queued = w.state().cities().get(city).unwrap().queue[0].item;
    for item in [placement, queued] {
        economy::can_produce(r, w.state(), city, item).unwrap();
        let c = w.state().cities().get(city).unwrap();
        let cost = economy::city_production_cost_hundredths(r, w.state(), c, item);
        economy::queue::place_order(
            r,
            w,
            city,
            c6_state::ProductionOrder {
                item,
                cost,
                progress: 0,
                fraction: 0,
            },
            false,
        );
    }
}

pub(super) fn mine(
    r: &CompiledRules,
    i: StockIds,
    w: &mut WorldMut<'_>,
    third: CityId,
    unit: UnitId,
    t: usize,
) {
    let plot = PlotId::new(if t == 51 { 3908 } else { 3993 });
    if t == 53 {
        let cost = economy::plot_purchase_cost(r, w.state(), A, third, plot).unwrap();
        assert_eq!(cost, 6500);
        economy::purchase_plot(r, w, third, plot, cost);
    }
    w.move_unit(unit, plot);
    let moves = crate::movement::max_movement(r, w.state(), unit);
    w.edit_unit(unit, |u| u.movement = moves);
    economy::can_build_improvement(r, w.state(), A, unit, i.mine).unwrap();
    economy::apply_build_improvement(r, i, w, unit, plot, i.mine);
    let player = w.state().players().get(A).unwrap();
    assert_eq!(
        economy::luxuries::monopolies::bonus(r, w.state(), player).gold,
        if t == 51 { 5 } else { 25 }
    );
    assert!(player.tech_boosts.contains(i.wheel.index()));
}

pub(super) fn buy(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    item: ProductionItem,
    amount: i64,
) {
    let price = economy::gold_purchase_cost_hundredths(r, w.state(), city, item).unwrap();
    assert_eq!(price, amount);
    assert!(w.state().players().get(A).unwrap().gold >= price);
    let rt = SimRuntime::rebuild(w.state());
    economy::purchases::purchase_with_payment(r, w, &rt, city, item, |w| {
        w.player_mut(A).unwrap().change_gold(-price)
    });
}

// Only the dates and counterparty survive. These conditional receipts
// isolate the two observed balance changes without inventing exports.
pub(super) fn receipt(w: &mut WorldMut<'_>) {
    use c6_state::diplomacy::{Deal, Terms};
    let mut terms = Terms::default();
    terms.request.gold_per_turn = 11;
    w.add_deal(Deal {
        from: A,
        to: PlayerId::new(1),
        active: true,
        expires: w.state().turn() + 30,
        terms,
    });
    let mut p = w.player_mut(A).unwrap();
    p.change_gold(900);
    p.change_diplomatic_favor(3);
}

pub(super) fn sample(r: &CompiledRules, s: &GameState, id: CityId, history: &Value, t: usize) {
    let c = s.cities().get(id).unwrap();
    let turn = t.to_string();
    assert_eq!(history["Population"][&turn], c.population, "T{t} {id:?}");
    assert_eq!(
        history["BuildingsConstructed"][&turn],
        c.buildings.count(),
        "T{t} {id:?} buildings"
    );
    assert_eq!(
        history["DistrictsConstructed"][&turn],
        c.districts.len() + c.wonder_districts.len(),
        "T{t} {id:?} districts"
    );
    let output = economy::city_output_whole(r, s, id);
    for (key, n) in ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
        .into_iter()
        .zip(output)
    {
        assert_eq!(
            history[key][&turn], n,
            "T{t} {id:?} {key} {output:?} {:?}",
            c.worked_plots
        );
    }
}

pub(super) fn score(r: &CompiledRules, s: &GameState, pair: &Value, t: usize) {
    let row = &pair["turns"][t - 1];
    let player = s.players().get(A).unwrap();
    assert_eq!(row["era"], player.ages.era_score, "T{t} era");
    assert_eq!(
        row["score"],
        crate::lifecycle::live_score(r, s, A).total(),
        "T{t} score"
    );
    if t <= 63 {
        assert_eq!(row["stats"]["Favor"], player.diplomatic_favor, "T{t} favor");
    }
}

// Only Charismatic Leader is reported by the era-filtered policy gossip.
// Isolationism and Corvée are conditional choices for the wildcard.
pub(super) fn cards(r: &CompiledRules, i: StockIds, w: &mut WorldMut<'_>, t: usize) {
    use progression::government;
    let player = w.state().players().get(A).unwrap();
    let mut slots = government::placements(r, w.state(), player);
    let clear = slots.iter().map(|entry| entry.position).collect::<Vec<_>>();
    let card = |key: &str| r.policies.iter().find(|d| d.key == key).unwrap().kind;
    for entry in &mut slots {
        if entry.policy == i.discipline && t == 69 {
            entry.policy = card("veterancy");
        } else if entry.policy == i.colonization {
            entry.policy = i.urban_planning
        } else if entry.position.slot == c6_rules::PolicySlotKind::Wildcard {
            entry.policy = card(if t == 64 { "corvee" } else { "isolationism" })
        }
    }
    government::prepare(
        r,
        w.state(),
        player,
        government::Loadout::Edit(&clear, &slots),
    )
    .unwrap()
    .unwrap()
    .apply(r, w, A);
}

// The T88 moment proves the Industry, not when each deposit was improved.
// Keep the two early Silver mines and supply a second Tobacco Plantation.
pub(super) fn currency(
    r: &CompiledRules,
    i: StockIds,
    mut state: GameState,
    pair: &Value,
    fourth: CityId,
) {
    use c6_state::delta::EnterpriseOpportunity::Industry;
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let site = PlotId::new(3234);
    assert_eq!(pair["end"]["plots"][3234]["im"], "IMPROVEMENT_INDUSTRY");
    if w.state().board().city_owner(site) != Some(fourth) {
        w.claim_plot_for_city(fourth, site);
    }
    // The moment also allows the second Plantation after Currency
    // on the same turn, which changes both the source and the location.
    let mut late = w.state().clone();
    let mut late_log = DeltaLog::new();
    let mut alt = late.world_mut(&mut late_log);
    alt.set_turn(88);
    progression::grant_technology(r, &mut alt, A, i.currency);
    alt.set_improvement(site, i.plantation);
    progression::constructed_improvement(r, &mut alt, site);
    let mut later = Vec::new();
    crate::engine::turn::income::report_progress(&mut alt, &mut later);
    let silver = w.state().board().resource(PlotId::new(3908)).unwrap();
    let tobacco = w.state().board().resource(site).unwrap();
    let notices = |events: Vec<GameEvent>| {
        events
            .into_iter()
            .filter_map(|event| match event {
                GameEvent::EnterpriseOpportunity {
                    player: A,
                    resource,
                    opportunity,
                } => Some((resource, opportunity)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        notices(later),
        [(silver, Industry(None)), (tobacco, Industry(Some(site)))]
    );
    w.set_improvement(site, i.plantation);
    w.remember_moment(PlayerId::new(2), MomentKey::Industry);
    w.set_turn(88);
    progression::grant_technology(r, &mut w, A, i.currency);
    let mut events = Vec::new();
    crate::engine::turn::income::report_progress(&mut w, &mut events);
    let notice = |p| GameEvent::EnterpriseOpportunity {
        player: A,
        resource: w.state().board().resource(PlotId::new(p)).unwrap(),
        opportunity: Industry(None),
    };
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(
                e,
                GameEvent::EnterpriseOpportunity { .. } | GameEvent::TechCompleted { .. }
            ))
            .cloned()
            .collect::<Vec<_>>(),
        [
            notice(3908),
            notice(3234),
            GameEvent::TechCompleted {
                player: A,
                tech: i.currency
            }
        ]
    );
    let kind = r.industry.as_ref().unwrap().kind;
    let unit = world::spawn_unit(r, &mut w, A, i.builder, site, None);
    assert_eq!(
        economy::can_build_improvement(r, w.state(), A, unit, kind),
        Ok(site)
    );
    let before = w.state().players().get(A).unwrap().ages.era_score;
    economy::apply_build_improvement(r, i, &mut w, unit, site, kind);
    assert_eq!(
        w.state().players().get(A).unwrap().ages.era_score - before,
        1
    );
}

pub(super) fn activate(
    r: &CompiledRules,
    i: StockIds,
    w: &mut WorldMut<'_>,
    towns: &[CityId],
    t: usize,
) -> Option<UnitId> {
    let (city, second) = (towns[0], towns[1]);
    let p = PlotId::new;
    let a = A;
    let mut trained = None;
    let rt = SimRuntime::rebuild(w.state());
    let before = w.state().players().get(a).unwrap().ages.era_score;
    let result = economy::settle_city_activation(r, w, &rt, city);
    if t == 68 {
        assert_eq!(
            w.state().players().get(a).unwrap().ages.era_score - before,
            3
        );
        let c = w.state().cities().get(city).unwrap();
        assert_eq!((c.population, c.food_stored, c.food_fraction), (8, 426, 61));
    }
    assert_eq!(
        result,
        match t {
            40 => Some(ProductionItem::Unit(i.trader)),
            46 | 52 => Some(ProductionItem::Unit(i.settler)),
            56 => Some(plaza(i)),
            68 => Some(artemis::item()),
            _ => None,
        },
        "T{t}"
    );
    if result == Some(ProductionItem::Unit(i.settler)) {
        trained = w.state().players().get(a).unwrap().units.last().copied();
        if t == 46 {
            order(w, city, ProductionItem::Unit(i.settler));
        }
        if t == 52 {
            order(w, city, plaza(i));
        }
    }
    if result == Some(ProductionItem::Unit(i.trader)) {
        let unit = *w.state().players().get(a).unwrap().units.last().unwrap();
        trained = Some(unit);
        let rt = SimRuntime::rebuild(w.state());
        crate::movement::transfer::prepare(r, w.state(), &rt, a, unit, p(3653))
            .unwrap()
            .apply(r, w);
        order(w, city, ProductionItem::Unit(i.settler));
    }
    if t == 48 {
        let candidates = economy::borders::candidates(r, w.state(), second);
        assert_eq!(candidates, [p(3820), p(3484)]);
        // Both previews can win. Only the latter is used in this control.
        let mut other = w.state().clone();
        let mut log = DeltaLog::new();
        let mut alt = other.world_mut(&mut log);
        *alt.gameplay_rng() = StockRng::from_seed(1);
        economy::settle_city_activation(r, &mut alt, &rt, second);
        assert_eq!(
            alt.state().cities().get(second).unwrap().next_culture_plot,
            Some(p(3820))
        );
        *w.gameplay_rng() = StockRng::from_seed(3);
    }
    let completed = economy::settle_city_activation(r, w, &rt, second);
    if t == 48 {
        assert_eq!(
            w.state().cities().get(second).unwrap().next_culture_plot,
            Some(p(3484))
        );
    }
    if t == 49 {
        assert_eq!(w.state().board().city_owner(p(3484)), Some(second));
    }
    for &town in &towns[2..] {
        assert_eq!(economy::settle_city_activation(r, w, &rt, town), None);
    }
    assert_eq!(
        completed,
        match t {
            41 => Some(ProductionItem::Building(i.monument)),
            50 => Some(ProductionItem::Building(i.granary)),
            61 => Some(harbor(i, 3570)),
            _ => None,
        },
        "T{t}"
    );
    if t == 41 {
        order(w, second, ProductionItem::Building(i.granary));
    }
    if t == 50 {
        order(w, second, harbor(i, 3570));
    }

    trained
}

pub(super) fn route(
    r: &CompiledRules,
    i: StockIds,
    w: &mut WorldMut<'_>,
    unit: UnitId,
    city: CityId,
) {
    let a = A;
    let moves = crate::movement::max_movement(r, w.state(), unit);
    w.edit_unit(unit, |u| u.movement = moves);
    let path = [3653, 3737, 3736, 3735, 3734, 3733].map(PlotId::new);
    w.update_player_sight(a, |s, _, _| {
        for plot in path {
            s.discovered.insert(plot.index());
        }
    });
    let route = economy::trade::prepare_route(r, w.state(), a, unit, city).unwrap();
    economy::trade::apply_establish_route(r, i, w, route);
}

pub(super) fn harbors(
    r: &CompiledRules,
    i: StockIds,
    w: &mut WorldMut<'_>,
    towns: &[CityId],
    t: usize,
) {
    let a = A;
    let p = PlotId::new;
    let before = w.state().players().get(a).unwrap().ages.era_score;
    let sites: &[(usize, u32)] = match t {
        61 => &[(1, 3570)],
        65 => &[(0, 3817)],
        _ => &[(2, 3741), (3, 3403)],
    };
    for &(n, x) in sites {
        let plot = p(x);
        if t == 65 {
            // Both crab deposits are explored for the adjacency calculation.
            w.update_player_sight(a, |s, b, _| {
                for q in [p(3816), p(3901)] {
                    s.discovered.insert(q.index());
                    s.remembered[q.index()].resource = b.resource(q).unwrap();
                    s.remembered[q.index()].terrain = b.terrain(q);
                }
            });
        }
        if t != 61 {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                towns[n],
                ProductionItem::District {
                    kind: i.harbor,
                    plot,
                },
            );
        }
        if t != 74 {
            let gold = economy::district_adjacency_yields(r, w.state(), i.harbor, plot).gold;
            assert_eq!(gold, if t == 61 { 200 } else { 600 });
        }
    }
    if t == 65 {
        let player = w.state().players().get(a).unwrap();
        assert!(player.tech_boosts.contains(i.cartography.index()));
        assert_eq!(player.ages.era_score - before, 4);
    }
}

pub(super) fn posts(events: &[GameEvent], t: usize, capital: CityId, second: CityId) {
    let posts = events
        .iter()
        .filter_map(|event| match event {
            GameEvent::TradingPostCreated(row) => {
                Some((row.player, row.city, row.plot, row.immediate))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    if t == 70 {
        assert_eq!(
            posts,
            [
                (A, second, PlotId::new(3653), false),
                (A, capital, PlotId::new(3733), false)
            ]
        );
    } else {
        assert!(posts.is_empty());
    }
}

pub(super) fn growth(r: &CompiledRules, s: &GameState, towns: &[CityId], t: usize) {
    let p = PlotId::new;
    let fourth = s.cities().get(towns[3]).unwrap();
    let fish = p(3152);
    let capital = towns[0];
    assert_eq!(economy::city_housing(r, s, capital), 9);
    assert_eq!(economy::city_housing(r, s, fourth.id), 5);
    if t == 67 {
        assert_eq!(fourth.next_culture_plot, Some(fish));
        assert_eq!(economy::border_turns(r, s, fourth.id), Some(1));
        assert_eq!(fourth.worked_plots, [p(3321), p(3318)]);
    } else {
        assert_eq!(fourth.worked_plots, [fish, p(3321)]);
        assert_eq!(fourth.food_stored, 1800);
        assert_eq!(
            economy::growth_forecast(r, s, fourth.id)
                .unwrap()
                .turns_until_growth,
            Some(2)
        );
        assert_eq!(s.cities().get(capital).unwrap().food_stored, 6700);
        assert_eq!(economy::food_threshold_hundredths(7), 7700);
        let forecast = economy::growth_forecast(r, s, capital).unwrap();
        assert_eq!(forecast.change_q8, 9 * 256);
        assert_eq!(forecast.turns_until_growth, Some(2));
    }
}

pub(super) fn capacity(r: &CompiledRules, w: &mut WorldMut<'_>, t: usize) {
    let mut events = Vec::new();
    economy::trade::check_capacity_notification(r, w, A, &mut events);
    if matches!(t, 31 | 70 | 73) {
        assert_eq!(
            events,
            [GameEvent::TradeRouteAvailable { player: A }],
            "T{t}"
        );
    } else {
        assert!(events.is_empty(), "T{t} {events:?}");
    }
}

pub(super) fn seventh(r: &CompiledRules, s: &GameState, id: CityId, history: &Value, t: usize) {
    let c = s.cities().get(id).unwrap();
    let turn = t.to_string();
    assert_eq!(history["Population"][&turn], c.population);
    assert!(c.worked_plots.contains(&PlotId::new(3570)));
    let [food, production, gold, science, culture, faith] = economy::city_output_whole(r, s, id);
    for (key, value) in [
        ("Food", food),
        ("Gold", gold),
        ("Science", science),
        ("Culture", culture),
        ("Faith", faith),
    ] {
        assert_eq!(history[key][&turn], value, "T{t} {key}");
    }
    // This control leaves Production one short after the seventh citizen.
    assert_eq!(history["Production"][&turn], production + 1);
}

pub(super) fn training(
    r: &CompiledRules,
    i: StockIds,
    w: &mut WorldMut<'_>,
    capital: CityId,
    second: CityId,
    t: usize,
) {
    let item = ProductionItem::Unit(i.trader);
    let capacity = economy::trade::trade_capacity(r, w.state(), A);
    assert_eq!(
        capacity,
        match t {
            69 => 1,
            70 => 2,
            _ => 3,
        }
    );
    assert_eq!(
        economy::can_produce(r, w.state(), capital, item).is_ok(),
        t != 69
    );
    if t == 69 {
        return;
    }
    // Reserve an additional Trader in a separate branch, without
    // assuming its city of origin in the submission.
    let mut branch = w.state().clone();
    let mut log = DeltaLog::new();
    let mut alt = branch.world_mut(&mut log);
    order(&mut alt, second, item);
    assert!(economy::can_produce(r, alt.state(), second, item).is_ok());
    assert_eq!(
        economy::can_produce(r, alt.state(), capital, item).is_ok(),
        t == 73
    );
}
