//! End-of-turn inventory and opening tax are different snapshots.
use super::*;
use crate::state::diplomacy::{Deal, Terms};
use crate::state::income::TICK;
use c6_core::{
    BuildingKind, CivicKind, GovernmentKind, ImprovementKind, PolicyKind, ResourceKind, UnitKind,
};
use c6_rules::MilitaryFormation::{Army, Corps, Single};

pub(super) fn check(d: &Value, state: &GameState) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let saved = &d["treasury"];
    let mut trial = state.clone();
    let mut context = crate::SimRuntime::setup();
    let mut w = trial.world_mut(&mut context);
    w.set_lowland(
        PlotId::new(num(&saved["lowland"])),
        crate::state::climate::Lowland::OneMeter,
    );
    for u in saved["units"].as_array().unwrap() {
        let kind = r.units.iter().find(|k| u[0] == k.key).unwrap().kind;
        let id = spawn_unit(&mut w, actor, kind, PlotId::new(num(&u[1])), None);
        w.edit_unit(id, |unit| {
            unit.formation = [Single, Corps, Army][num(&u[2]) as usize]
        });
    }
    let budget = |s: &GameState| economy::treasury::budget(r, s, actor, |_, _| {});
    let before = budget(w.state());
    assert_eq!(before.unit_disc, saved["discount"]);
    assert_eq!(before.gold.units, 2700);
    // The Chancery is the only damaged ordinary building. The barrier
    // cost uses a phase-zero control, with one saved lowland.
    assert_eq!(before.gold.reported_buildings, before.gold.buildings + 200);
    assert_eq!(before.gold.reported_districts, before.gold.districts);
    for row in saved["payments"].as_array().unwrap() {
        let mut terms = Terms::default();
        terms.give.gold_per_turn = num(&row[3]) as u16;
        w.add_deal(Deal {
            from: PlayerId::new(num(&row[0])),
            to: PlayerId::new(num(&row[1])),
            active: true,
            expires: num(&row[2]),
            terms,
        });
    }
    let current = budget(w.state());
    let bill = current.gold;
    assert_eq!((bill.incoming, bill.outgoing), (18000, 35000));
    assert_eq!(bill.income_excluding_trade(), before.gold.income + 35000);
    assert_eq!(
        current.net_precise(),
        before.net_precise() - 170 * 256 * TICK
    );
    assert_eq!((bill.buildings, bill.districts), (10700, 2700));
    assert_eq!(current.total.gold, 427772);
    assert_eq!(current.net_precise(), (427772 - 511 * 256) * TICK);

    // Compare the saved turn samples directly. Transactions outside the
    // activation can move the balance by whole amounts.
    let graph = d["graphs"]["TOTALGOLD"].as_array().unwrap();
    let balance = |i: usize| (graph[i - 1][1].as_f64().unwrap() * 256.) as i64;
    for i in 1..203 {
        assert_eq!(balance(i) / 256, d["turns"][i - 1]["stats"]["Gold"], "T{i}");
    }
    let net = saved["net"].as_i64().unwrap();
    assert_eq!(balance(203) - balance(202) - net, -14 * 256);
    assert_eq!(
        saved["balance"].as_i64().unwrap() - balance(203) - net,
        750 * 256
    );
    // Feed just the two saved inputs into balance settlement. No attempt
    // to apply the later inventory to the opening bill.
    w.set_treasury_precise(actor, balance(203) * TICK, 0);
    economy::treasury::settle_precise(
        &mut w,
        actor,
        net * TICK,
        current.unit_disc,
        &mut Vec::new(),
    );
    assert_eq!(
        w.state().players().get(actor).unwrap().gold_precise(),
        (saved["balance"].as_i64().unwrap() - 750 * 256) * TICK
    );

    // Project one collection and one fuel payment from the saved stocks,
    // without any fresh construction or trades.
    let fuel = [("coal", ResourceKind::Coal), ("oil", ResourceKind::Oil)];
    for (name, k) in fuel {
        w.player_mut(actor).unwrap().strategic_stock_mut()[k.index()] =
            num(&saved[name]["stock"]) as i32;
    }
    climate::sample(d, &mut w);
    let extraction = economy::stockpile::collect(&mut w, actor);
    economy::power::military_upkeep(&mut w, actor);
    economy::power::dispatch(&mut w, actor, Some(extraction));
    let p = w.state().players().get(actor).unwrap();
    for (name, k) in fuel {
        let n = |key: &str| num(&saved[name][key]) as i32;
        assert_eq!(extraction[k.index()] * 256, n("extracted"));
        assert_eq!(
            p.strategic_amount(k),
            n("stock") + n("extracted") / 256 + n("free") - n("units") - n("power") / 256
        );
    }
    climate::rail(d, &mut w);
}

#[test]
fn treasury_reports_inventory_separately_from_the_city_bill() {
    let r = stock_rules();
    let (mut s, actor, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().districts[0];
    let mut d = *w.state().districts().get(center).unwrap();
    d.kind = c6_core::DistrictKind::Campus;
    d.plot = PlotId::new(42);
    d.max_hp = 0;
    w.claim_plot_for_city(city, d.plot);
    let first = w.insert_district(d);
    d.plot = PlotId::new(43);
    w.claim_plot_for_city(city, d.plot);
    let second = w.insert_district(d);
    let bill = |s: &GameState| economy::treasury::gold_budget(r, s, actor);
    let both = bill(w.state());
    assert_eq!((both.districts, both.reported_districts), (100, 200));
    w.edit_district(first, |v| v.pillaged = true);
    w.edit_district(second, |v| v.completed = false);
    let mixed = bill(w.state());
    assert_eq!((mixed.districts, mixed.reported_districts), (100, 0));
    w.edit_district(second, |v| v.pillaged = true);
    assert_eq!(bill(w.state()).districts, 0);
    w.add_city_building(city, BuildingKind::Library);
    let intact = bill(w.state());
    w.pillage_building(city, BuildingKind::Library);
    let damaged = bill(w.state());
    assert_eq!(damaged.reported_buildings, intact.reported_buildings);
    assert_eq!(damaged.maintenance + 100, intact.maintenance);
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_opening_gold() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut state = opening(&d, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let gold = |turn: usize| {
        (d["graphs"]["TOTALGOLD"][turn - 1][1].as_f64().unwrap() * 256.) as i64 * TICK
    };
    assert_eq!(d["seat"]["difficulty"], "DIFFICULTY_DEITY");
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    w.set_treasury_precise(actor, gold(1), 0);
    let center = PlotId::new(2912);
    let vicinity: Vec<_> = w
        .state()
        .board()
        .geometry()
        .neighborhood(center, 10)
        .collect();
    for q in vicinity {
        let Some(key) = d["start"]["plots"][q.index()]["r"].as_str() else {
            continue;
        };
        let res = r
            .resources
            .iter()
            .find(|k| k.key.eq_ignore_ascii_case(&key[9..]))
            .unwrap();
        w.set_resource(q, res.kind);
    }
    let capital = &d["cities"][0];
    let history = report(&d, capital);
    w.set_turn(num(&capital["founded"]));
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(num(&capital["plot"])),
        String::new(),
    );
    // One compatible source of the two isolated +1 steps. First
    // meetings and envoy assignments are absent from the history.
    let envoy = |w: &mut crate::WorldMut<'_>, kind| {
        let minor = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::CityState,
            w.state().board().plot_count(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ));
        w.player_mut(minor).unwrap().set_city_state(Some(kind));
        w.set_met(actor, minor);
        diplomacy::give_free_envoy(w, actor, minor);
        minor
    };
    for turn in 3..=27 {
        w.set_turn(turn as u32);
        let t = turn.to_string();
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.population, history["Population"][&t]);
        assert_eq!(
            c.culture_border_count,
            [6, 11, 17, 26].into_iter().filter(|&n| turn > n).count() as u16
        );
        for (when, q) in [(6, 2826), (11, 3080), (17, 2745)] {
            let plot = PlotId::new(q);
            if turn == when {
                assert_eq!(c.next_culture_plot, Some(plot));
            }
            assert_eq!(c.territory.contains(&plot), turn > when);
        }
        if turn == 12 {
            assert_eq!(
                c.culture_stored * 64 + i32::from(c.culture_fraction),
                147 * 25
            );
            assert_eq!(c.worked_plots, [PlotId::new(2826), PlotId::new(3080)]);
        }
        if turn == 6 {
            envoy(&mut w, c6_rules::CityState::Taruga);
        }
        if turn == 17 {
            envoy(&mut w, c6_rules::CityState::Jerusalem);
        }
        if turn == 24 {
            let mut p = w.player_mut(actor).unwrap();
            p.insert_civic(CivicKind::ForeignTrade);
            p.set_trade_capacity(1);
        }
        if turn == 10 {
            assert_eq!(d["turns"][turn - 1]["stats"]["CivicsAcquired"], 1);
            let mut p = w.player_mut(actor).unwrap();
            p.insert_civic(CivicKind::CodeOfLaws);
            p.active_policies_mut().push(PolicyKind::GodKing);
        }
        let b = economy::treasury::budget(r, w.state(), actor, |_, y| {
            for (key, graph, ticks) in [
                ("Culture", "CULTURE", y.income.culture),
                ("Science", "SCIENCEPERTURN", y.income.science),
            ] {
                assert_eq!(ticks / 256, history[key][&t], "{key} t{t}");
                assert_eq!(
                    ticks,
                    (d["graphs"][graph][turn - 1][1].as_f64().unwrap() * 256.) as i64,
                    "{graph} t{t}"
                );
            }
            assert_eq!(y.income.gold / 256, history["Gold"][&t]);
            assert_eq!(y.income.faith / 256, history["Faith"][&t]);
            assert_eq!(y.food_q8 / 256, history["Food"][&t]);
            assert_eq!(y.production_q8 / 256, history["Production"][&t]);
        });
        assert_eq!(
            w.state().players().get(actor).unwrap().gold_precise(),
            gold(turn)
        );
        economy::treasury::settle_precise(
            &mut w,
            actor,
            b.net_precise(),
            b.unit_disc,
            &mut Vec::new(),
        );
        w.player_mut(actor)
            .unwrap()
            .change_faith(b.total.faith * 100 / 256);
        growth::capital(&d, &mut w, city, turn);
        match turn {
            // Carry only the unexplained net amounts. No recipient or
            // matching diplomatic action can be established.
            13 | 24 => {
                let amount = if turn == 13 { -25 } else { 25 };
                *w.player_mut(actor).unwrap().gold_mut() += amount * 100;
            }
            22 => {
                let row = &d["first_camp"];
                assert_eq!(row[0], turn);
                let plot = PlotId::new(num(&row[1]));
                let unit = spawn_unit(&mut w, actor, UnitKind::Warrior, plot, None);
                w.place_camp(plot, turn as u32);
                assert!(crate::world::activate_site(&mut w, plot, Some(unit)));
                assert_eq!(d["turns"][turn]["stats"]["BarbarianCampsCleared"], 1);
            }
            26 => {
                // The submitted pantheon and its founding turn are known.
                // Supply the player selection, with no rival balances.
                use crate::progression::religion;
                assert_eq!(d["graphs"]["TOTALPANTHEONSFOUNDED"][0][0], turn);
                w.set_pantheon_founder(Some(actor));
                let belief = r
                    .beliefs
                    .iter()
                    .find(|b| b.key == "earth_goddess")
                    .unwrap()
                    .id;
                religion::can_found_pantheon(r, w.state(), actor, belief).unwrap();
                religion::apply_found_pantheon(&mut w, actor, belief);
                assert_eq!(w.state().players().get(actor).unwrap().faith, 200);
                // Supply the Builder purchase matching the debit.
                let item = ProductionItem::Unit(UnitKind::Builder);
                // The center must be clear. Supply the Settler's next
                // recorded destination without reconstructing the path.
                assert_eq!(
                    economy::gold_purchase_cost_hundredths(r, w.state(), city, item),
                    None
                );
                let settler = w
                    .state()
                    .units()
                    .iter()
                    .find(|(_, u)| u.owner == actor && u.kind == UnitKind::Settler)
                    .unwrap()
                    .0;
                w.move_unit(settler, PlotId::new(num(&d["cities"][1]["plot"])));
                let cost =
                    economy::gold_purchase_cost_hundredths(r, w.state(), city, item).unwrap();
                assert_eq!(cost, 20000);
                *w.player_mut(actor).unwrap().gold_mut() -= cost;
                economy::purchase(&mut w, city, item);
            }
            _ => {}
        }
        assert_eq!(
            w.state().players().get(actor).unwrap().gold_precise(),
            gold(turn + 1),
            "T{turn}"
        );
    }
    envoy(&mut w, c6_rules::CityState::Akkad);
    growth::second_city(&d, &mut w, city, |w| {
        envoy(w, c6_rules::CityState::Mogadishu)
    });
    use crate::state::reports::GovernmentEvent::{GovernmentChanged, PolicyCleared};
    let changes: Vec<_> = context
        .reports()
        .progress
        .as_slice()
        .iter()
        .filter_map(|e| match e {
            crate::state::Report::Government { player, event } if *player == actor => Some(*event),
            _ => None,
        })
        .collect();
    assert_eq!(
        changes,
        [
            PolicyCleared(PolicyKind::UrbanPlanning),
            GovernmentChanged(GovernmentKind::Autocracy)
        ]
    );
    use crate::state::reports::BuilderChange::{Charges, Improved};
    let mut changes = context
        .reports()
        .cities
        .as_slice()
        .iter()
        .filter_map(|delta| match delta {
            crate::state::Report::Builder(row) => Some(row.change),
            _ => None,
        });
    for (plot, previous) in [(2828, 3), (2826, 2), (2824, 1)] {
        assert_eq!(
            changes.next(),
            Some(Improved {
                plot: PlotId::new(plot),
                improvement: ImprovementKind::Plantation
            })
        );
        assert_eq!(
            changes.next(),
            Some(Charges {
                previous,
                remaining: previous - 1
            })
        );
    }
    let site = PlotId::new(2488);
    assert_eq!(
        changes.next(),
        Some(Improved {
            plot: site,
            improvement: ImprovementKind::Mine
        })
    );
    assert_eq!(
        changes.next(),
        Some(Charges {
            previous: 3,
            remaining: 2
        })
    );
    assert!(changes.next().is_none());
    use crate::state::reports::CityPlotChange::{ImprovementWorked, Purchased};
    let reports: Vec<_> = context
        .reports()
        .cities
        .as_slice()
        .iter()
        .filter_map(|v| match v {
            crate::state::Report::CityPlot(row) if row.plot == site => Some(row.change),
            _ => None,
        })
        .collect();
    assert_eq!(
        reports,
        [Acquired, Purchased, Workers(1), ImprovementWorked(true)]
    );
    let sizes: Vec<_> = context
        .reports()
        .cities
        .as_slice()
        .iter()
        .filter_map(|d| match d {
            crate::state::Report::CityPopulation(row) if row.city == city => Some(row.population),
            _ => None,
        })
        .collect();
    // Both Settler payments, plus the zero-modifier callbacks on
    // the Scout, Warrior, both Settlers, purchased Builder and Trader.
    assert_eq!(sizes, [1, 2, 2, 3, 3, 2, 2, 3, 3, 3, 4, 3, 3, 4]);
    use crate::state::reports::CityPlotChange::{Acquired, Workers};
    let plots: Vec<_> = context
        .reports()
        .cities
        .as_slice()
        .iter()
        .filter_map(|e| match e {
            crate::state::Report::CityPlot(v) if v.city == city => Some((v.plot, v.change)),
            _ => None,
        })
        .collect();
    let claims: Vec<_> = plots
        .iter()
        .filter_map(|&(p, change)| (change == Acquired).then_some(p))
        .collect();
    assert_eq!(&claims[6..9], &[2826, 3080, 2745].map(PlotId::new));
    let stone = PlotId::new(3080);
    let cocoa = PlotId::new(2828);
    let index = plots.iter().position(|&v| v == (stone, Acquired)).unwrap();
    assert_eq!(
        &plots[index - 3..=index],
        &[
            (cocoa, Workers(0)),
            (PlotId::new(2826), Workers(1)),
            (stone, Workers(1)),
            (stone, Acquired)
        ]
    );
    assert!(plots[index + 1..].contains(&(cocoa, Workers(1))));
    let rewards: Vec<_> = context
        .reports()
        .sites
        .as_slice()
        .iter()
        .filter_map(|e| match e {
            crate::state::Report::VillageReward(v) => Some(v),
            _ => None,
        })
        .collect();
    assert_eq!(rewards.len(), 1);
    let reward = rewards[0];
    assert_eq!(reward.category, c6_rules::villages::Category::Survivors);
    assert!(matches!(
        reward.reward,
        c6_rules::villages::Reward::Population { .. }
    ));
    assert_eq!(reward.nearest_city, Some(city));
}

#[test]
#[ignore = "requires the prepared 228 pair with resource allocations"]
fn gotm_228_resource_assignments() {
    let (d, mut state) = restored();
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let mut p = w.player_mut(actor).unwrap();
    p.set_government(GovernmentKind::DigitalDemocracy);
    p.active_policies_mut().push(
        r.policies
            .iter()
            .find(|p| p.key == "sports_media")
            .unwrap()
            .kind,
    );
    restore_amenities(&d, &mut w);
}

pub(super) fn restore_amenities(d: &Value, w: &mut crate::WorldMut<'_>) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let account = &d["treasury"];
    let city_rows = d["cities"].as_array().unwrap();
    for row in city_rows {
        let id = w
            .state()
            .city_at_plot(PlotId::new(num(&row["plot"])))
            .unwrap()
            .0;
        for key in row["buildings"].as_array().unwrap() {
            let key = key.as_str().unwrap()[9..].to_ascii_lowercase();
            if let Some(b) = r
                .buildings
                .iter()
                .find(|b| b.key == key && (b.amenities > 0 || b.powered_amenities > 0))
                && !w.state().cities().get(id).unwrap().has_building(b.kind)
            {
                economy::create_building(w, id, b.kind);
            }
        }
        w.edit_city(id, |c| c.refresh_power_demand(r));
    }
    // Only the local deposits, grant and aggregate imports and exports
    // are required. Use one stand-in counterparty for the saved balances.
    let mut terms = Terms::default();
    for (key, amounts) in account["luxuries"].as_object().unwrap() {
        let k = r.resources.iter().find(|v| v.key == *key).unwrap().kind;
        let name = format!("RESOURCE_{}", key.to_ascii_uppercase());
        for (i, plot) in d["end"]["plots"].as_array().unwrap().iter().enumerate() {
            if plot["o"] == 0 && plot["r"] == name {
                w.set_resource(PlotId::new(i as _), k);
            }
        }
        if key == "toys" {
            w.player_mut(actor)
                .unwrap()
                .free_luxuries_mut()
                .push((k, 1));
        }
        for (i, basket) in [(1, &mut terms.request), (2, &mut terms.give)] {
            let n = num(&amounts[i]) as u16;
            if n > 0 {
                basket.resources.push((k, n));
            }
        }
    }
    w.add_deal(Deal {
        from: actor,
        to: PlayerId::new(1),
        active: true,
        expires: 204,
        terms,
    });
    // Recreate the last stored park awards before testing the distribution
    // at submission. Activation itself refreshes parks after allocation.
    crate::progression::parks::settle(w, actor);
    economy::allocate_luxuries(w, actor);
    check_amenities(d, w.state());
}

pub(super) fn check_amenities(d: &Value, s: &GameState) {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let account = &d["treasury"];
    let p = s.players().get(actor).unwrap();
    for (key, amounts) in account["luxuries"].as_object().unwrap() {
        let k = r.resources.iter().find(|v| v.key == *key).unwrap().kind;
        let a = economy::luxuries::supply(r, s, p, k).unwrap();
        assert_eq!(a.available(), amounts[0], "{key}");
        assert_eq!(a.imported, amounts[1], "{key}");
        assert_eq!(a.exported, amounts[2], "{key}");
    }
    for row in d["cities"].as_array().unwrap() {
        let q = num(&row["plot"]);
        let id = s.city_at_plot(PlotId::new(q)).unwrap().0;
        let a = economy::city_amenities(r, s, id);
        let saved = &row["amenities"];
        assert_eq!(a.civics, saved["civics"], "{q}");
        assert_eq!(a.improvements, saved["improvements"], "{q}");
        assert_eq!(a.parks, saved["parks"], "{q}");
        let local = matches!(q, 2905 | 2578 | 3586);
        assert_eq!(a.buildings, 2 * i32::from(local || q == 2912), "{q}");
        assert_eq!(a.districts, i32::from(local), "{q}");
        let near = |site, range| {
            s.board()
                .geometry()
                .distance(PlotId::new(q), PlotId::new(site))
                <= range
        };
        assert_eq!(a.wonders, 2 * i32::from(near(2660, 6)), "{q}");
        assert_eq!(
            a.regional,
            i32::from(near(2661, 6) || near(3504, 6))
                + i32::from(near(2661, 6))
                + 2 * i32::from(near(2904, 9)),
            "{q}"
        );
        assert_eq!(
            a.net(),
            if q == 2912 {
                11
            } else if matches!(q, 4009 | 4169) {
                9
            } else {
                8
            },
            "{q} {a:?}"
        );
    }
    let grants = &s.players().get(actor).unwrap().luxury_allocations;
    assert_eq!(grants.len(), 60);
    for (&(id, kind), saved) in grants
        .iter()
        .zip(account["allocations"].as_array().unwrap())
    {
        let c = s.cities().get(id).unwrap();
        assert_eq!(c.plot.index(), num(&saved[0]) as usize);
        assert_eq!(r.resource(kind).key, saved[1]);
    }
    for &id in &s.players().get(actor).unwrap().cities {
        let c = s.cities().get(id).unwrap();
        assert_eq!(
            grants.iter().filter(|row| row.0 == id).count(),
            c.luxury_amenities as usize
        );
    }
}
