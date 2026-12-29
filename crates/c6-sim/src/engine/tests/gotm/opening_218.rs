//! Dated village rewards on the saved terrain. Orders, locks, visits
//! between sites and the order of unrelated random draws are unknown.
use super::*;
use crate::{SimRuntime, economy, progression, world};
use c6_core::StockRng;
use c6_rules::Difficulty;

#[test]
#[ignore = "requires C6_GOTM_218_OPENING with the opening evidence from opening_218.py"]
fn gotm_218_opening_through_foreign_trade() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&pair, Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let a = PlayerId::new(0);
    let p = PlotId::new;
    let capital = &pair["cities"][0];
    let history = report(&pair, capital);
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    assert_eq!(capital["founded"], 1);
    assert_eq!(capital["plot"], 3733);
    assert_eq!(
        pair["opening_events"],
        serde_json::json!([
            [12, 3400, "GOODY_MILITARY_GRANT_SCOUT"],
            [15, 4074, "GOODY_GOLD_SMALL_MODIFIER"]
        ])
    );
    assert_eq!(
        pair["opening_research"],
        serde_json::json!([
            [19, "TECH_IRRIGATION"],
            [25, "TECH_ANIMAL_HUSBANDRY"],
            [31, "CIVIC_FOREIGN_TRADE"]
        ])
    );
    for site in w
        .state()
        .board()
        .geometry()
        .neighborhood(p(3733), 6)
        .collect::<Vec<_>>()
    {
        if let Some(name) = pair["start"]["plots"][site.index()]["r"].as_str() {
            let kind = r
                .resources
                .iter()
                .find(|k| k.key.eq_ignore_ascii_case(&name[9..]))
                .unwrap()
                .kind;
            w.set_resource(site, kind);
        }
    }
    for site in [3400, 4074] {
        assert_eq!(pair["start"]["plots"][site]["im"], "IMPROVEMENT_GOODY_HUT");
        w.place_village(p(site as u32));
    }
    w.set_turn(1);
    w.set_active_player(a);
    w.set_treasury_precise(a, 10 * 6400, 0);
    let mut player = w.player_mut(a).unwrap();
    player.set_human_difficulty(Some(Difficulty::Deity));
    player.set_current_tech(Some(i.pottery));
    player.set_current_civic(Some(i.c_code_of_laws));
    let city =
        crate::lifecycle::apply_found_city(r, i, &mut w, a, UnitId::NONE, p(3733), String::new());
    order(&mut w, city, ProductionItem::Unit(i.scout));
    let mut scouts = Vec::new();
    let mut builder = None;
    let mut second_city = None;
    let mut settler = None;
    for t in 2..=31usize {
        w.set_turn(t as u32);
        for (id, history) in std::iter::once((city, history))
            .chain(second_city.map(|id| (id, report(&pair, &pair["cities"][1]))))
        {
            let current = w.state().cities().get(id).unwrap();
            let turn = t.to_string();
            let output = economy::city_output_whole(r, w.state(), id);
            assert_eq!(history["Population"][&turn], current.population, "T{t}");
            for (key, n) in ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
                .into_iter()
                .zip(output)
            {
                assert_eq!(
                    history[key][&turn], n,
                    "T{t} {key} {:?} {output:?}",
                    current.worked_plots
                );
            }
        }
        let b = economy::treasury::budget(r, i, w.state(), a, |_, _| {});
        let player = w.state().players().get(a).unwrap();
        let row = &pair["turns"][t - 1];
        assert_eq!(row["era"], player.ages.era_score, "T{t}");
        for (key, ticks) in [
            ("CULTURE", b.total.culture),
            ("SCIENCEPERTURN", b.total.science),
            ("FAITHPERTURN", b.total.faith),
            ("TOTALGOLD", player.gold_precise() / 25),
        ] {
            let sample = &pair["graphs"][key][t - 1];
            assert_eq!(sample[0], t);
            assert_eq!(
                sample[1].as_f64().unwrap() * 256.,
                ticks as f64,
                "T{t} {key}"
            );
        }
        let tech = progression::credit_science_q8(r, &mut w, a, b.total.science);
        let civic = progression::credit_culture_q8(r, &mut w, a, b.total.culture);
        assert_eq!(
            tech,
            match t {
                10 => Some(i.pottery),
                19 => Some(i.irrigation),
                25 => Some(i.animal_husbandry),
                _ => None,
            },
            "T{t}"
        );
        assert_eq!(
            civic,
            match t {
                14 => Some(i.c_code_of_laws),
                31 => Some(i.c_foreign_trade),
                _ => None,
            },
            "T{t}"
        );
        economy::treasury::settle_precise(
            r,
            &mut w,
            a,
            b.net_precise(),
            b.unit_disc,
            &mut Vec::new(),
        );
        let mut owner = w.player_mut(a).unwrap();
        owner.set_faith_precise(owner.faith_precise() + b.total.faith * 25);
        economy::allocate_luxuries(r, &mut w, a);
        let rt = SimRuntime::rebuild(w.state());
        let completed = economy::settle_city_activation(r, &mut w, &rt, city);
        assert_eq!(
            completed,
            match t {
                9 => Some(ProductionItem::Unit(i.scout)),
                17 => Some(ProductionItem::Unit(i.builder)),
                23 => Some(ProductionItem::Unit(i.settler)),
                28 => Some(ProductionItem::Building(i.monument)),
                _ => None,
            },
            "T{t}"
        );
        if let Some(id) = second_city {
            let rt = SimRuntime::rebuild(w.state());
            economy::settle_city_activation(r, &mut w, &rt, id);
        }
        match t {
            5 => economy::citizens::lock(r, &mut w, city, p(3649), 1),
            8 => economy::citizens::lock(r, &mut w, city, p(3649), 0),
            9 | 18 => {
                // The observed debits allow these purchases without
                // identifying the plots. The camp yields 30 on Deity.
                if t == 9 {
                    scouts.push(*w.state().players().get(a).unwrap().units.last().unwrap());
                    order(&mut w, city, ProductionItem::Unit(i.builder));
                } else {
                    let warrior = world::spawn_unit(r, &mut w, a, i.warrior, p(3907), None);
                    w.place_camp(p(3907), 18);
                    assert!(world::activate_site(r, &mut w, p(3907), Some(warrior)));
                    let unit = builder.unwrap();
                    w.move_unit(unit, p(3732));
                    assert_eq!(
                        economy::can_build_improvement(r, w.state(), a, unit, i.farm),
                        Ok(p(3732))
                    );
                    economy::apply_build_improvement(r, i, &mut w, unit, p(3732), i.farm);
                }
                let site = if t == 9 { p(3815) } else { p(3735) };
                let cost = economy::plot_purchase_cost(r, w.state(), a, city, site).unwrap();
                assert_eq!(cost, 5000);
                economy::purchase_plot(r, &mut w, city, site, cost);
            }
            10 => w
                .player_mut(a)
                .unwrap()
                .set_current_tech(Some(i.irrigation)),
            12 | 15 => {
                let (scout, site, seed) = if t == 12 {
                    (scouts[0], p(3400), 2)
                } else {
                    (scouts[1], p(4074), 1)
                };
                w.move_unit(scout, site);
                // Isolate the two recorded outcomes. These streams
                // do not reconstruct the game's synchronized RNG.
                *w.gameplay_rng() = StockRng::from_seed(seed);
                assert!(world::activate_site(r, &mut w, site, Some(scout)));
                assert_eq!(w.state().units().get(scout).unwrap().xp, 5);
                if t == 12 {
                    let second = *w.state().players().get(a).unwrap().units.last().unwrap();
                    let u = w.state().units().get(second).unwrap();
                    assert_eq!((u.kind, u.plot, u.xp), (i.scout, p(3733), 0));
                    scouts.push(second);
                } else {
                    let belief = r.belief_by_collection_index(6).unwrap();
                    w.set_pantheon_founder(Some(a));
                    progression::religion::can_found_pantheon(r, w.state(), a, belief).unwrap();
                    progression::religion::apply_found_pantheon(&mut w, a, belief);
                    assert_eq!(w.state().players().get(a).unwrap().faith, 300);
                }
            }
            14 => {
                w.player_mut(a)
                    .unwrap()
                    .set_current_civic(Some(i.c_foreign_trade));
                w.player_mut(a)
                    .unwrap()
                    .active_policies_mut()
                    .push(i.urban_planning);
                w.claim_pantheon(PlayerId::new(7), r.belief_by_collection_index(0).unwrap());
            }
            17 => {
                builder = w.state().players().get(a).unwrap().units.last().copied();
                economy::citizens::lock(r, &mut w, city, p(3734), 1);
                order(&mut w, city, ProductionItem::Unit(i.settler));
            }
            19 => w
                .player_mut(a)
                .unwrap()
                .set_current_tech(Some(i.animal_husbandry)),
            20 | 25 => {
                let unit = builder.unwrap();
                let (site, kind) = if t == 20 {
                    (p(3735), i.plantation)
                } else {
                    (p(3564), i.camp)
                };
                if t == 20 {
                    economy::citizens::lock(r, &mut w, city, p(3734), 0);
                }
                w.move_unit(unit, site);
                let moves = crate::movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                assert_eq!(
                    economy::can_build_improvement(r, w.state(), a, unit, kind),
                    Ok(site)
                );
                economy::apply_build_improvement(r, i, &mut w, unit, site, kind);
            }
            23 => {
                settler = w.state().players().get(a).unwrap().units.last().copied();
                order(&mut w, city, ProductionItem::Building(i.monument));
            }
            26 => {
                assert_eq!(row["stats"]["NaturalWondersDiscovered"], 1);
                // Use the Arch for the world-first award. The witness and
                // the date Indonesia sent its first scientific envoy
                // are not supplied by the history.
                let wonder = w.state().board().natural_wonder(p(3212)).unwrap();
                let key =
                    progression::ages::Moment::First(c6_state::MomentKey::DiscoveredWonder(wonder));
                progression::ages::record_with_rules(r, &mut w, a, key);
                let minor = w.add_player(Player::new(
                    PlayerId::NONE,
                    String::new(),
                    PlayerKind::CityState,
                    w.state().board().plot_count(),
                    r.techs.len(),
                    r.civics.len(),
                    r.units.len(),
                    r.resources.len(),
                    i.chiefdom,
                ));
                w.player_mut(minor)
                    .unwrap()
                    .set_city_state(Some(c6_rules::CityState::Bologna));
                w.set_met(a, minor);
                crate::diplomacy::give_free_envoy(r, &mut w, a, minor);
            }
            27 => {
                let next = &pair["cities"][1];
                assert_eq!(next["founded"], t);
                let site = p(num(&next["plot"]));
                let unit = settler.unwrap();
                w.move_unit(unit, site);
                let id =
                    crate::lifecycle::apply_found_city(r, i, &mut w, a, unit, site, String::new());
                second_city = Some(id);
                let deer = p(3568);
                let cost = economy::plot_purchase_cost(r, w.state(), a, id, deer).unwrap();
                assert_eq!(cost, 5500);
                economy::purchase_plot(r, &mut w, id, deer, cost);
            }
            _ => {}
        }
    }
}
