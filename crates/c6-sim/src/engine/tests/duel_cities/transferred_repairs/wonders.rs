//! The completed building, the internal district and the collection can
//! have different lifetimes on the same plot.
use super::*;
use crate::state::works::{Slot, Venue, Work};
use crate::{
    modifiers::{self, EvalContext},
    progression::{culture, government, parks, works},
};
use c6_core::{ResourceKind, UnitKind};
use c6_core::{UnitId, WonderKind, Yields};
use c6_rules::{Channel, GreatPersonClass, RuleFlag, TargetKind, WorkKind};

fn kind(key: &str) -> WonderKind {
    stock_rules()
        .wonders
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

fn ring(s: &GameState, id: CityId) -> Vec<PlotId> {
    let c = s.cities().get(id).unwrap();
    c.territory
        .iter()
        .copied()
        .filter(|&p| p != c.plot)
        .collect()
}

fn scientist(s: &GameState, owner: PlayerId) -> bool {
    let mut ctx = EvalContext::for_player(owner);
    ctx.great_person = Some(GreatPersonClass::Scientist);
    modifiers::has_flag(stock_rules(), s, RuleFlag::ForeignRecruitmentEureka, &ctx)
}

fn rate(s: &GameState, city: CityId) -> Yields {
    let c = s.cities().get(city).unwrap();
    modifiers::sum_yields(
        stock_rules(),
        s,
        TargetKind::City,
        Channel::LocalYieldPercent,
        &EvalContext::for_city(c.owner, city),
    )
}

#[test]
fn blast_keeps_writing_appeal_and_adjacency_but_detaches_library_and_oxford() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, ROME);
    let center = s.cities().get(id).unwrap().plot;
    let sites = ring(&s, id);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let library = kind("great_library");
    let oxford = kind("oxford_university");
    let theater = r
        .districts
        .iter()
        .find(|d| d.role == c6_rules::DistrictRole::TheaterSquare)
        .unwrap()
        .kind;
    let adjacency =
        |s: &GameState| economy::district_adjacency_yields(r, s, theater, center).culture;
    let initial = adjacency(w.state());
    for (k, plot) in [(library, sites[0]), (oxford, sites[1])] {
        w.complete_wonder(k, id, plot);
        let venue = Venue::Wonder(k);
        w.edit_city(id, |c| c.venues.push(venue));
        w.edit_works(id, |v| {
            v.push(Work {
                authorship: None,
                relic: None,
                artifact: None,
                kind: WorkKind::Writing,
                creator: UnitId::NONE,
                slot: Slot {
                    city: id,
                    venue,
                    index: 0,
                },
                movable_on: 0,
            })
        });
    }
    let work = |s: &GameState| works::owner_output(r, s, s.cities().get(id).unwrap());
    let tourism = |s: &GameState| culture::city_tourism_per_turn(r, s, id).unwrap();
    let output = work(w.state());
    assert!(output.1 > 0);
    assert_eq!(tourism(w.state()), output.1 + 4);
    assert_eq!(rate(w.state(), id).science, 28);
    assert!(scientist(w.state(), ROME));
    assert_eq!(adjacency(w.state()), initial + 400);
    let appeal = parks::appeal(r, w.state(), center);
    crate::disasters::damage_structures(&mut w, sites[0]);
    assert!(scientist(w.state(), ROME));
    strike(&mut w, center);
    let mut s = reload(w.state());
    assert_eq!(adjacency(&s), initial + 400);
    // The pillaged center itself costs a point of appeal.
    assert_eq!(parks::appeal(r, &s, center), appeal - 1);
    assert_eq!(work(&s), output);
    assert_eq!(tourism(&s), output.1);
    assert_eq!(rate(&s, id).science, 8);
    assert!(!scientist(&s, ROME));
    for (k, p) in [(library, sites[0]), (oxford, sites[1])] {
        assert_eq!(s.wonder_city(k), Some(id));
        assert_eq!(s.operating_wonder_city(k), None);
        assert_eq!(economy::plot_yields(r, &s, p, Some(ROME)), Yields::ZERO);
    }
    let mut w = s.world_mut(&mut context);
    capture(&mut w, id, CHINA);
    assert!(!scientist(w.state(), CHINA));
    assert_eq!(work(w.state()), output);
    let repair = Wonder {
        kind: library,
        plot: sites[0],
    };
    let civic = r.wonder(library).prereq_civic.unwrap();
    w.player_mut(CHINA).unwrap().civics.insert(civic.index());
    assert!(economy::can_produce(r, w.state(), id, repair).is_err());
    w.add_city_building(id, c6_core::BuildingKind::Library);
    assert_eq!(price(w.state(), id, repair), 10000);
    queue(&mut w, id, repair, false);
    let rng = w.state().rng().gameplay;
    assert_eq!(invest(&mut w, id, 10000), Some(repair));
    assert_eq!(w.state().rng().gameplay, rng);
    assert!(scientist(w.state(), CHINA));
    assert_eq!(work(w.state()), output);
    assert_eq!(tourism(w.state()), output.1 + 2);
    assert_eq!(
        w.state()
            .cities()
            .get(id)
            .unwrap()
            .venues
            .iter()
            .filter(|&&v| v == Venue::Wonder(library))
            .count(),
        1
    );
}

#[test]
fn kilwa_repair_restores_bologna_without_repeating_envoys_or_random_draws() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, ROME);
    let plot = ring(&s, id)[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let k = kind("kilwa_kisiwani");
    let item = Wonder { kind: k, plot };
    let bologna = PlayerId::new(3);
    w.add_envoys(ROME, bologna, 3);
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Machinery.index());
    let science = |s: &GameState| {
        economy::envoys::Schedule::new(r, s, ROME)
            .yields(r, s.cities().get(id).unwrap(), None)
            .1
            .science
    };
    let before = w.state().players().get(ROME).unwrap();
    let initial = before.envoys_available;
    let buildings = before.buildings_constructed;
    economy::complete_item(&mut w, id, item);
    assert_eq!(science(w.state()), 15);
    assert_eq!(
        w.state().players().get(ROME).unwrap().envoys_available,
        initial + 3
    );
    strike(&mut w, plot);
    assert_eq!(science(w.state()), 0);
    assert_eq!(price(w.state(), id, item), 71000);
    let c = w.state().cities().get(id).unwrap();
    assert_eq!(
        economy::wonder_plots(r, w.state(), c, w.state().players().get(ROME).unwrap(), k)
            .collect::<Vec<_>>(),
        [plot]
    );
    queue(&mut w, id, item, false);
    assert!(w.state().board().wonder_site(plot).is_none());
    assert_eq!(invest(&mut w, id, 1000), None);
    let center = w.state().cities().get(id).unwrap().plot;
    w.set_fallout(center, 0);
    let district = w.state().board().district(center).unwrap();
    queue(&mut w, id, RepairDistrict(district), false);
    assert_eq!(
        w.state().cities().get(id).unwrap().suspended[0].progress,
        1000
    );
    queue(&mut w, id, item, true);
    strike(&mut w, plot);
    let c = w.state().cities().get(id).unwrap();
    assert!(c.suspended.iter().chain(&c.queue).all(|o| o.item != item));
    queue(&mut w, id, item, false);
    let rng = w.state().rng().gameplay;
    assert_eq!(invest(&mut w, id, 71000), Some(item));
    assert_eq!(w.state().rng().gameplay, rng);
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!(
        (p.buildings_constructed, p.wonders_constructed),
        (buildings + 1, 1)
    );
    assert_eq!(science(w.state()), 15);
    assert_eq!(p.envoys_available, initial + 3);
    lifecycle::ownership::transfer(&mut w, id, CHINA, 100);
    let s = reload(w.state());
    assert_eq!(s.wonder_city(k), Some(id));
    assert_eq!(s.players().get(ROME).unwrap().wonders_constructed, 1);
    assert_eq!(s.players().get(CHINA).unwrap().wonders_constructed, 0);
}

#[test]
fn ruhr_eiffel_and_forbidden_city_move_together_and_stop_on_blast() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let center = s.cities().get(id).unwrap().plot;
    let plots = ring(&s, id);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for (n, key) in ["ruhr_valley", "eiffel_tower", "forbidden_city"]
        .into_iter()
        .enumerate()
    {
        w.complete_wonder(kind(key), id, plots[n]);
    }
    w.set_improvement(plots[3], c6_core::ImprovementKind::Mine);
    let check = |s: &GameState, owner: PlayerId, on: bool| {
        let n = i32::from(on);
        assert_eq!(rate(s, id).production, 20 + 20 * n);
        let mut ctx = EvalContext::for_player(owner);
        ctx.plot.id = Some(plots[3]);
        assert_eq!(
            modifiers::sum_i32(r, s, TargetKind::Plot, Channel::Appeal, &ctx),
            2 * n
        );
        assert_eq!(
            modifiers::sum_yields(r, s, TargetKind::Plot, Channel::YieldFlat, &ctx).production,
            100 * n
        );
        let player = s.players().get(owner).unwrap();
        assert_eq!(government::policy_slots(r, s, player)[3], n as u8);
    };
    check(w.state(), CHINA, true);
    w.set_war(ROME, CHINA, true);
    lifecycle::ownership::transfer(&mut w, id, ROME, 100);
    check(w.state(), ROME, true);
    lifecycle::ownership::transfer(&mut w, id, CHINA, 100);
    check(w.state(), CHINA, true);
    economy::wonders::set_damage(&mut w, plots[0], true);
    economy::wonders::set_damage(&mut w, plots[1], true);
    economy::wonders::set_damage(&mut w, plots[2], true);
    check(w.state(), CHINA, false);
    assert_eq!(w.state().cities().get(id).unwrap().plot, center);
}

#[test]
fn unfinished_wonder_blocks_plot_yields_and_keeps_its_investment_through_fallout() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let plot = ring(w.state(), id)[0];
    w.set_terrain(plot, c6_rules::Terrain::Desert, false);
    w.set_feature(plot, c6_rules::Feature::None);
    w.set_resource(plot, ResourceKind::NONE);
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(r.wonder(WonderKind::Pyramids).prereq_tech.unwrap().index());
    let item = Wonder {
        kind: WonderKind::Pyramids,
        plot,
    };
    queue(&mut w, id, item, false);
    w.set_resource(plot, ResourceKind::Iron);
    assert_eq!(invest(&mut w, id, 1250), None);
    assert_eq!(
        economy::plot_yields(r, w.state(), plot, Some(ROME)),
        Yields::ZERO
    );
    strike(&mut w, plot);
    assert_eq!(w.state().board().wonder_site(plot).unwrap().city, id);
    assert!(!w.state().board().wonder_pillaged(WonderKind::Pyramids));
    assert_eq!(w.state().wonder_city(WonderKind::Pyramids), None);
    assert_eq!(
        w.state()
            .cities()
            .get(id)
            .unwrap()
            .suspended
            .iter()
            .find(|o| o.item == item)
            .unwrap()
            .progress,
        1250
    );
    assert!(economy::can_produce(r, w.state(), id, item).is_err());
    w.set_fallout(plot, 0);
    w.set_resource(plot, ResourceKind::NONE);
    queue(&mut w, id, item, false);
    assert_eq!(invest(&mut w, id, 20750), Some(item));
    assert_eq!(
        w.state().operating_wonder_city(WonderKind::Pyramids),
        Some(id)
    );
}

#[test]
fn blast_disables_the_bridge_in_live_and_remembered_navigation_but_not_panama() {
    use crate::movement::infrastructure;
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, ROME);
    let plots = ring(&s, id);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let bridge = r.wonders.iter().find(|d| d.bridge).unwrap().kind;
    let canal = r.wonders.iter().find(|d| d.canal).unwrap().kind;
    w.complete_wonder(bridge, id, plots[0]);
    w.complete_wonder(canal, id, plots[1]);
    assert!(infrastructure::bridge(r, w.state(), plots[0]));
    let before = visibility::snapshot_plot_for_player(r, w.state(), ROME, plots[0]);
    assert!(!before.wonder_pillaged);
    let target = w.state().cities().get(id).unwrap().plot;
    strike(&mut w, target);
    assert!(!infrastructure::bridge(r, w.state(), plots[0]));
    assert!(infrastructure::canal(r, w.state(), plots[1]));
    let seen = visibility::snapshot_plot_for_player(r, w.state(), ROME, plots[0]);
    assert_eq!(seen.wonder, bridge);
    assert!(seen.wonder_pillaged);
    w.remember_plot(ROME, plots[0], seen);
    let s = reload(w.state());
    assert_eq!(
        s.players().get(ROME).unwrap().remembered[plots[0].index()],
        seen
    );
}

#[test]
fn powered_biosphere_and_regional_colosseum_drop_and_reactivate_without_losing_their_sites() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let plots = ring(&s, id);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let hydro = r
        .buildings
        .iter()
        .find(|b| b.key == "hydroelectric_dam")
        .unwrap()
        .kind;
    w.add_city_building(id, hydro);
    let free = |s: &GameState| economy::power::free_power(r, s, s.cities().get(id).unwrap());
    let amenities = |s: &GameState| economy::city_net_amenities(r, s, id);
    let initial = (free(w.state()), amenities(w.state()));
    assert!(initial.0 > 0);
    w.complete_wonder(kind("biosphere"), id, plots[0]);
    w.complete_wonder(kind("colosseum"), id, plots[1]);
    for damaged in [false, true, false] {
        for &plot in &plots[..2] {
            economy::wonders::set_damage(&mut w, plot, damaged);
        }
        let active = i32::from(!damaged);
        assert_eq!(free(w.state()), initial.0 * (1 + 2 * active));
        assert_eq!(amenities(w.state()), initial.1 + 2 * active);
    }
}

#[test]
fn acquiring_damaged_wonders_keeps_permanent_training_but_charges_wait_for_repair() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let plots = ring(&s, city);
    let home = capital(&s, CHINA);
    let units = ring(&s, home);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let k = kind("terracotta_army");
    let archaeologist = r
        .units
        .iter()
        .find(|u| u.wonder_training.is_some_and(|(kind, _)| kind == k))
        .unwrap();
    let training = archaeologist.wonder_training.unwrap().1;
    w.complete_wonder(k, city, plots[0]);
    w.complete_wonder(WonderKind::Pyramids, city, plots[1]);
    let old = spawn_unit(&mut w, ROME, UnitKind::Builder, plots[2], None);
    w.edit_unit(old, |u| u.charges = 3);
    let new = spawn_unit(&mut w, CHINA, UnitKind::Builder, units[0], None);
    w.edit_unit(new, |u| u.charges = 3);
    let first = spawn_unit(&mut w, CHINA, archaeologist.kind, units[1], None);
    for &p in &plots[..2] {
        economy::wonders::set_damage(&mut w, p, true);
        economy::wonders::set_damage(&mut w, p, true);
    }
    assert_eq!(w.state().units().get(old).unwrap().charges, 2);
    lifecycle::ownership::transfer(&mut w, city, CHINA, 100);
    assert!(w.state().unit_grants(first).training.has(training));
    let later = spawn_unit(&mut w, CHINA, archaeologist.kind, units[2], None);
    crate::progression::creation_effects(&mut w, later, false);
    assert!(!w.state().unit_grants(later).training.has(training));
    assert_eq!(w.state().units().get(new).unwrap().charges, 3);
    let repair = Wonder {
        kind: WonderKind::Pyramids,
        plot: plots[1],
    };
    w.player_mut(CHINA)
        .unwrap()
        .techs
        .insert(r.wonder(WonderKind::Pyramids).prereq_tech.unwrap().index());
    queue(&mut w, city, repair, false);
    assert_eq!(price(w.state(), city, repair), 5500);
    let roster = w.state().players().get(CHINA).unwrap().units.clone();
    assert_eq!(invest(&mut w, city, 5500), Some(repair));
    assert_eq!(w.state().units().get(new).unwrap().charges, 4);
    assert_eq!(w.state().players().get(CHINA).unwrap().units, roster);
    lifecycle::ownership::transfer(&mut w, city, ROME, 100);
    assert!(w.state().unit_grants(first).training.has(training));
    assert!(!w.state().unit_grants(later).training.has(training));
    assert_eq!(w.state().units().get(new).unwrap().charges, 3);
}

mod effects;

#[test]
fn inherited_marsh_bonus_waits_for_building_restoration() {
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let sites = ring(w.state(), city);
    for &q in &sites {
        w.set_terrain(q, c6_rules::Terrain::Grassland, false);
        w.set_resource(q, ResourceKind::NONE);
        w.set_feature(q, c6_rules::Feature::None);
    }
    let [hill, marsh, wonder] = [sites[0], sites[1], sites[2]];
    w.set_terrain(hill, c6_rules::Terrain::Grassland, true);
    w.set_feature(hill, c6_rules::Feature::Woods);
    for q in [marsh, wonder] {
        w.set_feature(q, c6_rules::Feature::Marsh);
    }
    w.complete_wonder(kind("etemenanki"), city, wonder);
    w.edit_city(city, |c| c.population = 1);
    crate::lifecycle::ownership::transfer(&mut w, city, ROME, 50);
    assert_eq!(w.state().cities().get(city).unwrap().worked_plots, [hill]);
    economy::reassign_citizens(&mut w, city);
    assert_eq!(w.state().cities().get(city).unwrap().worked_plots, [marsh]);
}
