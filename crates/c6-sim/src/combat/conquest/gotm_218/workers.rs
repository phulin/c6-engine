//! Check the income window between conquest and full citizen reassignment.
use super::*;
use crate::lifecycle::ownership::{self, CaptureDisposition};
use c6_rules::{Age, Feature};
use c6_state::WorldMut;

#[test]
fn gotm_218_capture_keeps_placement_jobs_until_city_activation() {
    capture(2214, false);
    capture(2880, false);
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_last_captures_opening_food_and_gold() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let pair: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let plots = &pair["end"]["plots"];
    assert_eq!(plots[2213]["f"], "FEATURE_REEF");
    for (i, res, improvement) in [
        (2216, "RESOURCE_CRABS", "IMPROVEMENT_FISHING_BOATS"),
        (2297, "RESOURCE_FISH", "IMPROVEMENT_FISHING_BOATS"),
        (2882, "RESOURCE_MAIZE", "IMPROVEMENT_FARM"),
    ] {
        assert_eq!(plots[i]["r"], res);
        assert_eq!(plots[i]["im"], improvement);
        assert_eq!(plots[i]["p"], false);
    }
    assert_eq!(plots[2877]["r"], "RESOURCE_OIL");
    assert_eq!(plots[3048]["wonder_type"], "BUILDING_PYRAMIDS");
    for plot in [2214, 2880] {
        let history = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["plot"] == plot && c["owner"] == 0)
            .unwrap();
        let (population, food, production, gold, faith) = capture(plot, false);
        for (name, n) in [
            ("Population", population),
            ("Food", food),
            ("Production", production),
            ("Gold", gold),
            ("Faith", faith),
        ] {
            assert_eq!(history[name]["147"], n, "{name} at {plot}");
        }
    }
}

#[test]
fn gotm_218_hanging_gardens_growth_after_capture() {
    capture(2214, true);
}

// Stand-in attacker and defenders. Use the surviving jobs, their XP2 upgrades
// and controlled amenities. Neither save records the individual attack orders.
fn capture(plot: u32, gardens: bool) -> (i32, i32, i32, i32, i32) {
    capture_jobs(plot, gardens, false)
}

#[test]
fn gotm_218_harbor_repair_before_starvation() {
    capture_jobs(2880, false, true);
}

fn capture_jobs(plot: u32, gardens: bool, repair: bool) -> (i32, i32, i32, i32, i32) {
    let (r, ids) = stock_rules();
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [a, b] = [PlayerId::new(0), PlayerId::new(1)];
    let p = PlotId::new;
    let resource = |key| r.resources.iter().find(|k| k.key == key).unwrap().kind;
    let found = |w: &mut WorldMut<'_>, owner, center| {
        lifecycle::apply_found_city(r, ids, w, owner, UnitId::NONE, p(center), String::new())
    };
    w.player_mut(a)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    let home = found(&mut w, a, 3733);
    // Only sources within nine tiles of either conquest affect population
    // pressure. Represent seats 2 and 3 with the next two local slots.
    let third = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        84 * 54,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        ids.chiefdom,
    ));
    for (owner, center, population) in [
        (b, 2543, 14),
        (third, 1882, 3),
        (a, 1969, 12),
        (a, 3464, 3),
        (a, 3636, 5),
    ] {
        let source = found(&mut w, owner, center);
        w.edit_city(source, |c| c.population = population);
    }
    w.set_active_player(a);
    w.set_met(a, b);
    w.set_met(a, third);
    w.edit_age(a, |age| age.age = Age::Golden);
    w.edit_age(b, |age| age.age = Age::Golden);
    w.edit_age(third, |age| age.age = Age::Dark);
    let chamber = r
        .buildings
        .iter()
        .find(|d| d.key == "gov_tall")
        .unwrap()
        .kind;
    w.add_city_building(home, chamber);
    let legacy = r
        .policies
        .iter()
        .find(|d| d.key == "republican_legacy")
        .unwrap()
        .kind;
    if repair {
        let mut player = w.player_mut(a).unwrap();
        player.set_government(ids.merchant_republic);
        player.complete_tech(r.district(ids.harbor).prereq_tech.unwrap());
    }
    w.player_mut(a).unwrap().active_policies_mut().push(legacy);
    if gardens {
        let host = found(&mut w, a, 2317);
        let kind = r
            .wonders
            .iter()
            .find(|d| d.key == "hanging_gardens")
            .unwrap()
            .kind;
        w.complete_wonder(kind, host, p(2401));
    }
    let sea = plot == 2214;
    let ring = w
        .state()
        .board()
        .geometry()
        .neighborhood(p(plot), 1)
        .collect::<Vec<_>>();
    for site in ring {
        let terrain = match site.index() {
            2298 | 2215 | 2129 | 2213 | 2297 | 2881 | 2796 => Terrain::Coast,
            2214 | 2130 => Terrain::Grassland,
            _ => Terrain::Desert,
        };
        w.set_terrain(site, terrain, false);
    }
    let city = found(&mut w, b, plot);
    w.set_turn(146);
    w.edit_city(city, |c| {
        c.population = if sea { 3 } else { 4 };
        c.food_stored = 800;
        c.previous_production = Some(c6_state::PreviousProduction::Unit(ids.warrior));
        // Prior owner cooldowns are controls. Neither should survive capture.
        c.growth_notices.starvation = Some(146);
        c.growth_notices.housing = Some(146);
        c.locked_plots.push(p(plot + 1));
    });
    if sea {
        w.set_feature(p(2213), Feature::Reef);
        w.set_feature(p(2130), Feature::Woods);
        w.claim_plot_for_city(city, p(2216));
        w.set_terrain(p(2216), Terrain::Coast, false);
        w.set_resource(p(2216), resource("crabs"));
        w.set_resource(p(2297), ids.fish);
        for i in [2216, 2297] {
            w.set_improvement(p(i), ids.fishing_boats);
        }
        let mut player = w.player_mut(a).unwrap();
        player.complete_tech(ids.cartography);
        player.complete_civic(
            r.civics
                .iter()
                .find(|c| c.key == "colonialism")
                .unwrap()
                .kind,
        );
        w.add_city_building(city, ids.ancient_walls);
    } else {
        for i in [2882, 2877, 3048] {
            w.claim_plot_for_city(city, p(i));
        }
        w.set_terrain(p(2882), Terrain::Plains, false);
        w.set_terrain(p(2877), Terrain::Desert, false);
        w.set_terrain(p(3048), Terrain::Desert, false);
        w.set_resource(p(2882), resource("maize"));
        w.set_improvement(p(2882), ids.farm);
        w.set_resource(p(2877), ids.oil);
        // The save has free Oil visibility, not the Refining technology.
        w.player_mut(a).unwrap().insert_revealed_resource(ids.oil);
        w.add_city_building(city, ids.monument);
        w.complete_wonder(ids.pyramids, city, p(3048));
    }
    let (kind, site) = if sea {
        (ids.theater_square, p(2130))
    } else {
        (ids.harbor, p(2796))
    };
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        c6_state::ProductionItem::District { kind, plot: site },
    );
    if !sea {
        let district = w.state().board().district(site).unwrap();
        if repair {
            w.edit_district(district, |d| d.construction_cost = 131);
        }
        w.damage_district(r, district);
    }
    w.set_war(a, b, true);
    let attacker = world::spawn_unit(r, &mut w, a, ids.caravel, p(plot + 1), None);
    let rt = SimRuntime::rebuild(w.state());
    assert_eq!(
        super::super::take_city(r, &mut w, &rt, attacker, city),
        Some(city)
    );
    ownership::resolve(r, &mut w, city, CaptureDisposition::Keep);
    w.move_unit(attacker, p(plot));
    // The v16 symmetric ledger holds 505 grievances on turn 147.
    let already = w.state().diplomacy().get(a, b).grievances;
    w.add_grievances(a, b, 505 - already);
    assert_eq!(
        economy::city_net_amenities(r, w.state(), city),
        if sea { 0 } else { -1 }
    );
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.food_stored, 0);
    assert_eq!(c.previous_production, None);
    assert!(c.locked_plots.is_empty());
    let mut jobs = c.worked_plots.clone();
    jobs.sort_unstable();
    if sea {
        assert_eq!(jobs, [p(2213), p(2297)]);
    } else {
        assert_eq!(jobs, [p(2877), p(2881), p(2882)]);
    }
    if !sea {
        super::income::pyramids(w.state());
    }
    let y = economy::city_yields(r, w.state(), city);
    let opening = (
        i32::from(c.population),
        y.food / 100,
        y.production / 100,
        y.gold / 100,
        y.faith / 100,
    );
    assert_eq!(
        opening,
        if sea {
            (2, 7, 1, 2, 1)
        } else {
            (3, 5, 2, 1, 0)
        }
    );
    if repair {
        let district = w.state().board().district(site).unwrap();
        let item = c6_state::ProductionItem::RepairDistrict(district);
        let cost = economy::city_production_cost_hundredths(r, w.state(), c, item);
        assert_eq!(cost, 3300);
        assert_eq!(
            economy::district_progress_q8(r, w.state(), c, kind),
            98 * 256
        );
        economy::queue::place_order(
            r,
            &mut w,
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
    w.set_turn(147);
    let rt = SimRuntime::rebuild(w.state());
    economy::settlement::settle_city_activation(r, &mut w, &rt, city);
    let c = w.state().cities().get(city).unwrap();
    let mut jobs = c.worked_plots.clone();
    jobs.sort_unstable();
    let y = economy::city_yields(r, w.state(), city);
    if repair {
        // Two production with Merchant Republic's 294/256 multiplier.
        assert_eq!(economy::district_progress_q8(r, w.state(), c, kind), 25676);
        assert_eq!(c.previous_production, None);
    }
    assert_eq!(c.population, 2);
    assert_eq!(c.growth_notices.starvation, (!sea).then_some(147));
    assert_eq!(c.growth_notices.food_focus, None);
    assert_eq!(c.growth_notices.amenities, None);
    assert_eq!(c.growth_notices.housing, None);
    // The two cities share a founder and the same capped grievance loss.
    // At 2880 the new population no longer starves, so no extra -4.
    let pressure = crate::diplomacy::loyalty::identity_pressure_q8(r, w.state(), c);
    let change = if sea { -2032 } else { -6912 };
    assert_eq!(c.identity.last_change_q8, change);
    use crate::diplomacy::loyalty::LoyaltyTrend;
    assert_eq!(
        LoyaltyTrend::at_rate(c.loyalty_q8(), change),
        LoyaltyTrend::Losing {
            turns: if sea { 6 } else { 1 }
        }
    );
    assert_eq!(pressure, if sea { -240 } else { -20 * 256 });
    if sea {
        assert_eq!(c.loyalty_q8(), 10768);
        if gardens {
            // A 15% bonus adds 38 ticks to 256. At loyalty 50 the city
            // retains 73 per surplus Food. The stored bar uses 6400 units.
            assert_eq!(i32::from(c.food_fraction) + 64 * c.food_stored, 219 * 25);
        }
        assert_eq!(jobs, [p(2216), p(2297)]);
        assert_eq!((y.food, y.production, y.gold), (700, 150, 400));
    } else {
        assert_eq!(c.loyalty_q8(), 23 * 256);
        assert_eq!(
            (y.production, y.gold, y.science, y.culture, y.faith),
            (0, 0, 0, 0, 0)
        );
        assert_eq!(jobs, [p(2877), p(2882)]);
        assert_eq!((y.food, c.food_stored, c.food_fraction), (400, 2300, 0));
    }
    opening
}

// Controlled branch at the same center. A defender built during activation
// must already be counted when evaluating martial law. Without the defender,
// the same starting loyalty instead triggers a transfer after assignment.
#[test]
fn gotm_218_standalone_activation_checks_the_new_garrison_before_revolt() {
    use c6_state::{ProductionItem, ProductionOrder};
    let (r, ids) = stock_rules();
    for train in [false, true] {
        let mut s = world_for_pair();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let [a, b] = [PlayerId::new(0), PlayerId::new(1)];
        let mut found = |owner, center| {
            lifecycle::apply_found_city(
                r,
                ids,
                &mut w,
                owner,
                UnitId::NONE,
                PlotId::new(center),
                String::new(),
            )
        };
        found(a, 3733);
        let capital = found(b, 2543);
        let city = found(a, 2880);
        w.set_met(a, b);
        w.set_war(a, b, true);
        w.edit_city(capital, |c| c.population = 14);
        w.edit_city(city, |c| {
            c.original_owner = b;
            c.owner_before_occupation = Some(b);
            c.occupied = true;
            c.set_loyalty_q8(20 * 256);
        });
        let item = ProductionItem::Unit(ids.warrior);
        if train {
            let cost = r.unit(ids.warrior).cost * 100;
            economy::queue::place_order(
                r,
                &mut w,
                city,
                ProductionOrder {
                    item,
                    cost,
                    progress: 0,
                    fraction: 0,
                },
                false,
            );
            // A saved production credit can finish even with suppressed yields.
            w.edit_city(city, |c| c.production_salvage = cost);
        }
        let rt = SimRuntime::rebuild(w.state());
        let result = economy::settle_city_activation(r, &mut w, &rt, city);
        assert_eq!(result, train.then_some(item));
        let c = w.state().cities().get(city).unwrap();
        if train {
            assert_eq!((c.owner, c.loyalty), (a, 5));
        } else {
            assert_eq!(
                w.state().players().get(c.owner).unwrap().kind,
                PlayerKind::FreeCities
            );
        }
    }
}

#[test]
fn gotm_218_harbor_transfer_remembers_only_live_requirements_until_the_next_district_signal() {
    use c6_rules::PolicySlotKind;
    use c6_state::{PolicyPlacement, PolicyPosition, ProductionItem};
    let (r, i) = stock_rules();
    let legacy = r
        .policies
        .iter()
        .find(|d| d.key == "republican_legacy")
        .unwrap()
        .kind;
    let card = PolicyPlacement {
        policy: legacy,
        position: PolicyPosition {
            slot: PolicySlotKind::Wildcard,
            index: 0,
        },
    };
    let [a, b] = [PlayerId::new(0), PlayerId::new(1)];
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let p = PlotId::new;
    for (owner, plot) in [(a, 3733), (b, 2543)] {
        lifecycle::apply_found_city(r, i, &mut w, owner, UnitId::NONE, p(plot), String::new());
    }
    w.set_terrain(p(2796), Terrain::Coast, false);
    let city = lifecycle::apply_found_city(r, i, &mut w, b, UnitId::NONE, p(2880), String::new());
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind: i.harbor,
            plot: p(2796),
        },
    );
    let harbor = w.state().board().district(p(2796)).unwrap();
    w.damage_district(r, harbor);
    w.player_mut(a).unwrap().set_policy_slots(&[card]);
    ownership::transfer(r, &mut w, city, a, 50);
    let saved = serde_json::to_vec(w.state()).unwrap();
    let mut restored: GameState = serde_json::from_slice(&saved).unwrap();
    assert_eq!(&restored, w.state());
    let mut w = restored.world_mut(&mut log);
    let rates = |w: &WorldMut<'_>| {
        (
            economy::city_net_amenities(r, w.state(), city),
            economy::city_housing(r, w.state(), city),
        )
    };
    let attached = rates(&w);
    assert!(w.state().districts().get(harbor).unwrap().pillaged);
    w.player_mut(a).unwrap().set_policy_slots(&[card]);
    assert_eq!(rates(&w), attached);
    let mut moved = w.state().clone();
    w.player_mut(a).unwrap().remove_policy(0);
    let absent = rates(&w);
    assert_eq!(attached, (absent.0 + 1, absent.1 + 1));
    w.player_mut(a).unwrap().set_policy_slots(&[card]);
    assert_eq!(rates(&w), absent);

    let mut moved_log = DeltaLog::new();
    let mut branch = moved.world_mut(&mut moved_log);
    let mut relocated = card;
    relocated.position.index = 1;
    branch.player_mut(a).unwrap().set_policy_slots(&[relocated]);
    assert_eq!(rates(&branch), absent);

    // Exercise the same requirement from a government on reacquisition.
    ownership::transfer(r, &mut w, city, b, 50);
    w.player_mut(a).unwrap().remove_policy(0);
    w.player_mut(a)
        .unwrap()
        .set_government(i.classical_republic);
    ownership::transfer(r, &mut w, city, a, 50);
    assert_eq!(rates(&w), attached);
    w.edit_district(harbor, |d| d.construction_cost += 1);
    assert_eq!(rates(&w), attached);
    // Internal wonder placement is also a construction signal.
    w.claim_plot_for_city(city, p(3048));
    w.complete_wonder(i.pyramids, city, p(3048));
    assert_eq!(rates(&w), absent);
    ownership::transfer(r, &mut w, city, b, 50);
    ownership::transfer(r, &mut w, city, a, 50);
    assert_eq!(rates(&w), absent);
    w.edit_district(harbor, |d| d.pillaged = false);
    assert_eq!(rates(&w), attached);
    w.damage_district(r, harbor);
    assert_eq!(rates(&w), absent);
}

#[test]
fn gotm_218_revival_and_gift_record_pressure_even_at_full_loyalty() {
    use crate::diplomacy::loyalty::{LoyaltyTrend, identity_pressure_q8, settle_city_loyalty};
    use c6_rules::GovernorKind::{Magnus, Reyna};
    let (r, ids) = stock_rules();
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [indonesia, revived] = [PlayerId::new(0), PlayerId::new(1)];
    let found = |w: &mut WorldMut<'_>, owner, center| {
        lifecycle::apply_found_city(
            r,
            ids,
            w,
            owner,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        )
    };
    found(&mut w, indonesia, 3733);
    let capital = found(&mut w, revived, 1882);
    let gift = found(&mut w, indonesia, 2332);
    let nearby = found(&mut w, indonesia, 1969);
    found(&mut w, indonesia, 3008);
    w.edit_city(nearby, |c| c.population = 12);
    w.edit_city(capital, |c| {
        c.identity.liberator = Some(indonesia);
        c.population = 3;
        c.luxury_amenities = 1;
    });
    w.edit_city(gift, |c| c.change_loyalty_q8(100));
    ownership::transfer(r, &mut w, gift, revived, 100);
    assert_eq!(
        w.state()
            .cities()
            .get(gift)
            .unwrap()
            .identity
            .last_change_q8,
        0
    );
    w.set_met(indonesia, revived);
    w.edit_age(indonesia, |age| age.age = Age::Golden);
    w.edit_age(revived, |age| age.age = Age::Dark);
    // Control the sources independently of the observed city balances.
    w.player_mut(indonesia)
        .unwrap()
        .tourism_mut()
        .dominant_over
        .insert(revived.index());
    w.player_mut(revived).unwrap().set_governor_titles(2);
    w.assign_governor(revived, Magnus, capital);
    w.assign_governor(revived, Reyna, gift);
    economy::reassign_citizens(r, &mut w, capital);
    w.edit_city(gift, |c| c.luxury_amenities = 1);
    assert_eq!(economy::city_net_amenities(r, w.state(), gift), 0);
    let rt = SimRuntime::rebuild(w.state());
    // The liberator cannot pressure 1882. At 2332, one local citizen
    // contributes 128 ticks against 95 from plot 3008 at distance eight.
    for (city, pressure, change) in [(capital, 5120, 7168), (gift, 880, 2928)] {
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(identity_pressure_q8(r, w.state(), c), pressure);
        assert!(!settle_city_loyalty(r, &mut w, &rt, city));
        let c = w.state().cities().get(city).unwrap();
        assert_eq!((c.loyalty_q8(), c.identity.last_change_q8), (25600, change));
        assert_eq!(
            LoyaltyTrend::at_rate(c.loyalty_q8(), change),
            LoyaltyTrend::Gaining { turns: 0 }
        );
    }
    // The XP2 quotient truncates to Q8 before taking the ceiling.
    assert_eq!(
        LoyaltyTrend::at_rate(513, -512),
        LoyaltyTrend::Losing { turns: 1 }
    );
    assert_eq!(
        LoyaltyTrend::at_rate(514, -512),
        LoyaltyTrend::Losing { turns: 2 }
    );
}
