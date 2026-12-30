//! Closing appointments and promotion flags survive independently of the
//! project rates. The graphs count promotions and appointments separately.
use super::*;
use c6_core::CityId;
use c6_rules::{GovernorKind::*, GovernorPromotion::*};
use crate::state::governors::GovernorEvent::*;

pub(super) fn restore(pair: &Value, w: &mut WorldMut<'_>, cities: &[CityId]) {
    let roster = pair["governors"].as_array().unwrap();
    let titles = pair["graphs"]["GOVERNORTITLES"].as_array().unwrap();
    let governors = [Pingala, Liang, Moksha, Magnus, Reyna, Amani, Victor];
    w.player_mut(A)
        .unwrap()
        .set_governor_titles(titles.len() as u8);
    for (n, governor) in governors.into_iter().enumerate() {
        let row = &roster[n];
        assert_eq!(
            row["name"],
            [
                "EDUCATOR",
                "BUILDER",
                "CARDINAL",
                "RESOURCE_MANAGER",
                "MERCHANT",
                "AMBASSADOR",
                "DEFENDER"
            ][n]
        );
        assert_eq!(row["turn"], [32, 76, 91, 96, 120, 122, 126][n]);
        assert_eq!(row["plot"], [3427, 2924, 3338, 3131, 3096, 1498, 2176][n]);
        assert_eq!(row["turns"], governor.turns_to_establish());
        assert!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .can_appoint_governor(governor)
        );
        w.appoint_governor(A, governor);
    }
    // Restore earned titles in prerequisite order. The graphs do not
    // identify each promoted governor on the eleven intervening dates.
    for promotion in [
        Researcher,
        Connoisseur,
        Grants,
        SpaceInitiative,
        ZoningCommissioner,
        SurplusLogistics,
        Harbormaster,
        TaxCollector,
        Contractor,
        RenewableEnergy,
        Affluence,
    ] {
        assert!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .can_promote_governor(promotion)
        );
        w.promote_governor(A, promotion);
    }
    for (row, governor) in roster.iter().zip(governors) {
        let p = w.state().players().get(A).unwrap();
        assert_eq!(
            p.governor_title_count(governor) as usize,
            row["titles"].as_array().unwrap().len()
        );
        if governor == Amani {
            // The foreign host is absent from the project control.
            assert_eq!(row["owner"], 18);
            continue;
        }
        assert_eq!(row["owner"], 0);
        let city = cities
            .iter()
            .copied()
            .find(|&id| w.state().cities().get(id).unwrap().plot == PlotId::new(num(&row["plot"])))
            .unwrap();
        w.assign_governor(A, governor, city);
    }
    for _ in 0..5 {
        w.advance_governors(A);
    }
    let events = w
        .take_progress()
        .filter_map(|delta| match delta {
            crate::state::Report::GovernorChanged { player: A, event }
                if !matches!(event, TitlesGranted(_)) =>
            {
                Some(event)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    for (pair, g) in events.chunks_exact(2).zip(governors) {
        assert_eq!(pair, [BasePromotion(g), Appointed(g)]);
    }
    assert_eq!(
        events.iter().filter(|e| matches!(e, Appointed(_))).count(),
        roster.len()
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, BasePromotion(_) | Promoted(_)))
            .count(),
        titles.len()
    );
    assert_eq!(w.state().players().get(A).unwrap().governor_titles, 0);
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_solar_transfer_recalculates_both_loads() {
    use crate::diplomacy::{influence, loyalty};
    let data = pair();
    let (r, i) = stock_rules();
    let mut state = opening(&data, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let merchant = &data["governors"][4];
    assert_eq!(merchant["plot"], 3096);
    assert_eq!(
        merchant["effects"]["RENEWABLE_ENERGY_IMPROVEMENT_PLOTS_GOLD"],
        9357
    );
    let site = PlotId::new(3094);
    let plot = &data["end"]["plots"][3094];
    assert_eq!(plot["im"], "IMPROVEMENT_SOLAR_FARM");
    assert_eq!(plot["oc"], data["cities"][2]["id"]);
    assert_eq!(data["cities"][2]["plot"], 2924);
    for (center, amount, count) in [("3096", 0, 0), ("2924", 512, 1)] {
        let entry = data["free_sources"][center]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a[3] == 3094)
            .unwrap();
        assert_eq!(entry, &serde_json::json!([amount, 1, count, 3094]));
    }

    // Supply a swap while Reyna is established. The zero entry proves
    // withdrawal at the old host but cannot date it relative to her posting.
    let [recipient, donor] = [2924, 3096].map(|q| {
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(q),
            String::new(),
        )
    });
    w.transfer_territory(recipient, PlotId::new(3010));
    w.transfer_territory(donor, site);
    let solar = r
        .improvements
        .iter()
        .find(|k| k.key == "solar_farm")
        .unwrap()
        .kind;
    let builder = crate::world::spawn_unit(r, &mut w, A, i.builder, site, None);
    economy::apply_build_improvement(r, i, &mut w, builder, site, solar);
    w.player_mut(A).unwrap().set_governor_titles(5);
    loyalty::assign_governor(r, &mut w, A, Reyna, donor);
    for title in [Harbormaster, TaxCollector, Contractor, RenewableEnergy] {
        w.promote_governor(A, title);
    }
    for id in [recipient, donor] {
        economy::create_building(r, &mut w, id, i.research_lab);
    }
    let panel = |w: &WorldMut<'_>, city| {
        let p = economy::power::CityPower::current(r, w.state(), city).unwrap();
        (p.free, p.required, p.missing)
    };
    for _ in 0..4 {
        influence::advance(r, &mut w, A);
        assert_eq!(panel(&w, donor), (2, 0, 0));
    }
    influence::advance(r, &mut w, A);
    assert_eq!(panel(&w, donor), (4, 3, 0));
    economy::create_building(r, &mut w, donor, i.factory);
    assert_eq!(panel(&w, donor), (4, 3, 0));
    assert_eq!(panel(&w, recipient), (0, 0, 0));
    let before = economy::city_yields(r, w.state(), donor).science;
    economy::citizens::swap(r, w.state(), A, recipient, site)
        .unwrap()
        .apply(r, &mut w);
    assert_eq!(panel(&w, donor), (0, 5, 5));
    assert_eq!(panel(&w, recipient), (2, 3, 1));
    assert!(economy::city_yields(r, w.state(), donor).science < before);
    assert!(
        w.state()
            .cities()
            .get(recipient)
            .unwrap()
            .ever_generated_power
    );
}

#[test]
fn renewable_loads_follow_active_sources_only() {
    use crate::diplomacy::{influence, loyalty};
    let (r, i) = stock_rules();
    let (mut s, city, other) = renewable_cities();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let solar = r
        .improvements
        .iter()
        .find(|d| d.key == "solar_farm")
        .unwrap()
        .kind;
    let site = PlotId::new(43);
    let panel = |w: &WorldMut<'_>| {
        let p = economy::power::CityPower::current(r, w.state(), city).unwrap();
        (p.free, p.required, p.missing)
    };
    w.player_mut(A).unwrap().set_governor_titles(4);
    loyalty::assign_governor(r, &mut w, A, Reyna, city);
    for title in [Harbormaster, TaxCollector, RenewableEnergy] {
        w.promote_governor(A, title);
    }
    economy::create_building(r, &mut w, city, i.factory);
    for _ in 0..5 {
        influence::advance(r, &mut w, A);
    }
    assert_eq!(panel(&w), (0, 0, 0));
    let builder = crate::world::spawn_unit(r, &mut w, A, i.builder, site, None);
    economy::apply_build_improvement(r, i, &mut w, builder, site, solar);
    assert_eq!(panel(&w), (4, 2, 0));
    economy::create_building(r, &mut w, city, i.research_lab);
    loyalty::assign_governor(r, &mut w, A, Reyna, other);
    assert_eq!(panel(&w), (2, 5, 3));
    crate::progression::government::pillage_building(r, &mut w, city, i.factory);
    loyalty::assign_governor(r, &mut w, A, Reyna, city);
    assert_eq!(panel(&w), (4, 3, 0));
    // A prior fuel delivery survives damage and destruction. Neither a
    // second hit nor removing the inactive object changes demand.
    w.edit_city(city, |c| {
        c.power_supplied = 5;
        c.free_power_at_dispatch = 4;
    });
    crate::progression::government::pillage_building(r, &mut w, city, i.research_lab);
    w.damage_improvement_with_rules(r, site);
    assert_eq!(panel(&w), (0, 0, 0));
    let building = |key: &str| r.buildings.iter().find(|d| d.key == key).unwrap().kind;
    economy::create_building(r, &mut w, city, building("broadcast_center"));
    w.damage_improvement_with_rules(r, site);
    w.remove_improvement(r, site);
    assert_eq!(panel(&w), (0, 0, 0));
    w.set_improvement(site, solar);
    w.remove_improvement(r, site);
    assert_eq!(panel(&w), (0, 3, 2));
    economy::create_building(r, &mut w, city, building("hydroelectric_dam"));
    economy::create_building(r, &mut w, city, building("airport"));
    assert_eq!(panel(&w), (8, 3, 0));
    loyalty::assign_governor(r, &mut w, A, Reyna, other);
    assert_eq!(panel(&w), (6, 4, 0));
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_renewable_promotion_and_ground_lasers() {
    use crate::{
        diplomacy::{influence, loyalty},
        progression::space,
    };
    let data = pair();
    let (r, i) = stock_rules();
    let mut state = opening(&data, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let reyna = &data["governors"][4];
    let liang = &data["governors"][1];
    assert_eq!(reyna["plot"], 3096);
    assert_eq!(liang["plot"], 2924);
    assert_eq!(
        liang["effects"]["GUILDMASTER_ADDITIONAL_BUILDER_CHARGES"],
        2949
    );
    assert_eq!(
        reyna["effects"]["RENEWABLE_ENERGY_IMPROVEMENT_BUILDING_GOLD"],
        9358
    );
    assert_eq!(
        liang["effects"]["ZONING_COMMISSIONER_FASTER_DISTRICT_CONSTRUCTION"],
        9472
    );
    let titles = data["graphs"]["GOVERNORTITLES"].as_array().unwrap();
    assert_eq!(titles[16][0], 204);
    assert_eq!(titles.last().unwrap()[0], 215);
    let [city, other, host] = [2924, 3096, 3461].map(|q| {
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(q),
            String::new(),
        )
    });
    let biosphere = r
        .wonders
        .iter()
        .find(|d| d.key == "biosphere")
        .unwrap()
        .kind;
    w.complete_wonder(biosphere, host, PlotId::new(3291));
    let site = PlotId::new(3094);
    let solar = r
        .improvements
        .iter()
        .find(|k| k.key == "solar_farm")
        .unwrap()
        .kind;
    w.transfer_territory(city, site);
    w.set_improvement(site, solar);
    w.player_mut(A).unwrap().set_governor_titles(4);
    w.player_mut(A).unwrap().space_mut().space_stage = 4;
    w.set_turn(218);
    let power = |s: &GameState| {
        let p = economy::power::CityPower::current(r, s, city).unwrap();
        (p.free, p.required, p.missing, space::speed(r, s, A))
    };
    for launch in data["lasers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l[1] == 2924)
    {
        assert_eq!(launch[2], false);
        space::complete(r, &mut w, city, c6_rules::SpaceProject::TerrestrialLaser);
    }
    // Isolate the one farm and both recorded ground projects. Substitute
    // Reyna for Liang and supply the final promotion after establishment.
    loyalty::assign_governor(r, &mut w, A, Reyna, city);
    for title in [Harbormaster, TaxCollector] {
        w.promote_governor(A, title);
    }
    for _ in 0..5 {
        influence::advance(r, &mut w, A);
    }
    let gold = |s: &GameState| economy::plot_yields(r, s, site, Some(A)).gold;
    let base = gold(w.state());
    assert_eq!(power(w.state()), (6, 10, 4, 0));
    w.promote_governor(A, RenewableEnergy);
    assert_eq!(gold(w.state()), base + 200);
    assert_eq!(power(w.state()), (6, 10, 4, 0));
    assert_eq!(economy::power::free_power_at_plot(r, w.state(), site), 6);
    let mut restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut context = crate::SimRuntime::setup();
    let mut w = restored.world_mut(&mut context);
    for t in 219..=221 {
        w.set_turn(t);
        economy::power::settle(r, &mut w, A);
        assert_eq!(power(w.state()), (6, 10, 4, 0));
    }
    economy::create_building(r, &mut w, city, i.research_lab);
    loyalty::assign_governor(r, &mut w, A, Reyna, other);
    assert_eq!(gold(w.state()), base);
    assert_eq!(power(w.state()), (6, 10, 4, 0)); // no bonus to withdraw
    loyalty::assign_governor(r, &mut w, A, Reyna, city);
    assert_eq!(power(w.state()), (12, 13, 1, 0));
    assert_eq!(economy::power::free_power_at_plot(r, w.state(), site), 12);
    crate::progression::government::pillage_building(r, &mut w, city, i.research_lab);
    economy::power::settle(r, &mut w, A);
    assert_eq!(power(w.state()), (12, 10, 0, 2));
}

fn renewable_cities() -> (GameState, CityId, CityId) {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 10, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        100,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let [city, other] = [42, 47].map(|q| {
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(q),
            String::new(),
        )
    });
    (s, city, other)
}

#[test]
fn renewable_promotion_leaves_old_requirements_until_reattachment() {
    let (r, _) = stock_rules();
    let (mut s, city, other) = renewable_cities();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let dam = r
        .buildings
        .iter()
        .find(|d| d.key == "hydroelectric_dam")
        .unwrap()
        .kind;
    let solar = r
        .improvements
        .iter()
        .find(|d| d.key == "solar_farm")
        .unwrap()
        .kind;
    let [old, annexed, new] = [41, 43, 32].map(PlotId::new);
    for q in [old, annexed, new] {
        w.transfer_territory(city, q);
    }
    w.add_city_building(city, dam);
    w.set_improvement(old, solar);
    w.set_improvement(annexed, solar);
    w.set_improvement_pillaged(annexed, true);
    w.reattach_improvement_power(annexed);
    w.player_mut(A).unwrap().set_governor_titles(4);
    w.assign_governor(A, Reyna, city);
    for title in [Harbormaster, TaxCollector] {
        w.promote_governor(A, title);
    }
    for _ in 0..5 {
        w.advance_governors(A);
    }
    let power = |s: &GameState| economy::power::free_power(r, s, s.cities().get(city).unwrap());
    let gold = |s: &GameState| economy::city_yields(r, s, city).gold;
    let before = gold(w.state());
    assert_eq!(power(w.state()), 10);
    w.promote_governor(A, RenewableEnergy);
    assert!(gold(w.state()) > before);
    assert_eq!(power(w.state()), 10);
    w.set_improvement(new, solar);
    assert_eq!(power(w.state()), 14);
    // Repair attaches a second set without retesting the annexed set.
    w.set_improvement_pillaged(annexed, false);
    assert_eq!(power(w.state()), 18);
    w.pillage_building(city, dam);
    assert_eq!(power(w.state()), 12);
    w.add_city_building(city, dam);
    assert_eq!(power(w.state()), 20);
    w.transfer_territory(other, old);
    w.transfer_territory(city, old);
    assert_eq!(power(w.state()), 22);
    w.set_improvement_pillaged(annexed, true);
    w.set_improvement_pillaged(annexed, false);
    assert_eq!(power(w.state()), 20);
    assert!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .pending_renewables
            .is_empty()
    );
}
