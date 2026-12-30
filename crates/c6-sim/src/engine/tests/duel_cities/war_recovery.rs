//! War weariness through a negotiated peace on the default Duel map.
use super::*;
use crate::{CityOrder, CombatOrder, Command, DiplomacyOrder, GameEvent};
use c6_rules::Era;
use crate::state::diplomacy::{CitySettlement, WarCause};

fn resume(s: &GameState, actor: PlayerId, turn: u32) -> Simulator {
    let mut state: GameState = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
    assert_eq!(&state, s);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(actor);
    w.set_turn(turn);
    visibility::refresh_all(stock_rules().0, &mut w);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

fn outpost(w: &mut WorldMut<'_>) -> CityId {
    let (r, ids) = stock_rules();
    let s = w.state();
    let b = s.board();
    let center = s.cities().get(capital(s, ROME)).unwrap().plot;
    let site = b
        .geometry()
        .neighborhood(center, 8)
        .find(|&p| {
            b.is_passable_land(p)
                && b.owner(p).is_none()
                && b.natural_wonder(p).is_none()
                && !b.has_goody(p)
                && !b.has_camp(p)
                && b.resource(p).is_none()
                && s.cities()
                    .iter()
                    .all(|(_, c)| b.geometry().distance(c.plot, p) >= 4)
                && !s.units().iter().any(|(_, u)| u.plot == p)
                && b.geometry()
                    .neighborhood(p, 1)
                    .any(|q| q != p && b.is_passable_land(q))
        })
        .unwrap();
    let settler = spawn_unit(r, w, ROME, ids.settler, site, None);
    lifecycle::can_found_city(r, w.state(), ROME, settler).unwrap();
    lifecycle::apply_found_city(r, ids, w, ROME, settler, site, String::new())
}

fn declare() -> (Simulator, CityId) {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(ROME, CHINA);
    w.set_world_era(Era::Medieval);
    w.player_mut(ROME)
        .unwrap()
        .insert_civic(stock_rules().1.c_defensive_tactics);
    let city = outpost(&mut w);
    w.edit_city(city, |c| c.population = 6);
    let mut sim = resume(&state, CHINA, 1);
    sim.execute(
        CHINA,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: ROME }),
    )
    .unwrap();
    (sim, city)
}

fn assault(sim: &mut Simulator, actor: PlayerId, city: CityId, hp: i16) {
    let (r, ids) = stock_rules();
    let mut s = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let plot = w.state().cities().get(city).unwrap().plot;
    let b = w.state().board();
    let from = b
        .geometry()
        .neighborhood(plot, 1)
        .find(|&p| {
            p != plot
                && b.is_passable_land(p)
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap();
    let attacker = spawn_unit(r, &mut w, actor, ids.warrior, from, None);
    w.edit_city(city, |c| c.hp = hp);
    *sim = resume(&s, actor, s.turn());
    let mode = AttackMode::Melee;
    let plan =
        combat::prepare_unit_attack(r, sim.state(), sim.runtime(), actor, attacker, mode, plot)
            .unwrap();
    let preview = combat::forecast_attack(r, sim.state(), sim.runtime(), plan);
    assert_eq!(preview.defender_damage >= i32::from(hp), hp == 1);
    sim.execute(
        actor,
        Command::Combat(CombatOrder::Attack {
            attacker,
            plot,
            mode,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().board().owner(plot) == Some(actor), hp == 1);
}

fn keep(sim: &mut Simulator, owner: PlayerId, city: CityId) {
    let mut resumed = resume(sim.state(), owner, sim.state().turn());
    let cmd = Command::City(CityOrder::ResolveCapture {
        city,
        disposition: CaptureDisposition::Keep,
    });
    assert_eq!(
        sim.execute(owner, cmd.clone()).unwrap(),
        resumed.execute(owner, cmd).unwrap()
    );
    assert_eq!(sim.state(), resumed.state());
}

#[test]
fn melee_uses_the_post_combat_border_but_the_pre_combat_opponent() {
    let (sim, city) = declare();
    for (era, hp, motherland, points) in [
        (Era::Ancient, 200, false, 32),
        (Era::Medieval, 200, false, 68),
        (Era::Medieval, 1, false, 34),
        (Era::Future, 1, false, 52),
        (Era::Future, 200, true, 104),
        (Era::Future, 1, true, 0),
    ] {
        let mut state = sim.snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_world_era(era);
        if motherland {
            let policy = stock_rules()
                .0
                .policies
                .iter()
                .find(|p| p.key == "defense_of_motherland")
                .unwrap()
                .kind;
            w.player_mut(CHINA)
                .unwrap()
                .active_policies_mut()
                .push(policy);
        }
        let mut branch = resume(&state, CHINA, 1);
        assault(&mut branch, CHINA, city, hp);
        let d = branch.state().diplomacy();
        assert_eq!(d.get(CHINA, ROME).weariness, points);
        assert_eq!(d.get(ROME, CHINA).weariness, 0);
    }
}

fn occupied() -> (Simulator, CityId) {
    let (mut sim, city) = declare();
    assault(&mut sim, CHINA, city, 1);
    keep(&mut sim, CHINA, city);
    let mut s = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // Stage the intervening campaign to leave exactly six losses at activation.
    w.change_weariness(CHINA, ROME, 2450 - 34);
    w.change_weariness(ROME, CHINA, 1950);
    diplomacy::weariness::settle(&mut w, CHINA);
    let c = w.state().cities().get(city).unwrap();
    assert!(c.occupied);
    assert_eq!((c.population, c.loyalty, c.weariness_amenities), (4, 50, 5));
    assert_eq!(
        w.state()
            .cities()
            .get(capital(w.state(), CHINA))
            .unwrap()
            .weariness_amenities,
        1
    );
    w.edit_city(city, |c| c.set_loyalty_q8(50 * 256 + 100));
    (resume(&s, CHINA, 11), city)
}

fn peace(sim: &mut Simulator, city: CityId, settlement: CitySettlement) {
    use diplomacy::deals::Order;
    let mut terms = diplomacy::conquest::peace_terms(sim.state(), CHINA, ROME).unwrap();
    let items = terms.peace.as_mut().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].city, city);
    items[0].settlement = settlement;
    let expected = items[0];
    sim.execute(CHINA, Command::Deal(Order::Offer { to: ROME, terms }))
        .unwrap();
    assert!(sim.state().cities().get(city).unwrap().occupied);
    *sim = resume(sim.state(), ROME, 11);
    let report = sim
        .execute(ROME, Command::Deal(Order::Accept { from: CHINA }))
        .unwrap();
    assert!(report.events.contains(&GameEvent::CitySettled {
        term: expected,
        former_owner: ROME
    }));
    let s = sim.state();
    assert!(!s.is_at_war(ROME, CHINA));
    let c = s.cities().get(city).unwrap();
    assert!(!c.occupied);
    assert_eq!((c.population, c.loyalty_q8()), (4, 50 * 256 + 100));
    assert_eq!(s.diplomacy().get(CHINA, ROME).weariness, 400);
    assert_eq!(s.diplomacy().get(ROME, CHINA).weariness, 0);
}

#[test]
fn returning_an_outpost_refunds_the_charge_and_discards_the_occupiers_allocation() {
    let (mut sim, city) = occupied();
    peace(&mut sim, city, CitySettlement::Return);
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!((c.owner, c.weariness_amenities), (ROME, 0));
    assert!(c.occupation_grievances.is_empty());
    assert_eq!(sim.state().diplomacy().get(CHINA, ROME).grievances, 150);
    keep(&mut sim, ROME, city);
    assert!(
        !sim.state()
            .diplomacy()
            .get(CHINA, ROME)
            .occupies_original_city
    );
    assert!(sim.state().pending_capture().is_none());
}

#[test]
fn cession_recovers_after_income_and_reconquest_reduces_population_again() {
    let (mut sim, city) = occupied();
    peace(&mut sim, city, CitySettlement::Cede);
    let s = sim.state();
    assert_eq!(s.diplomacy().get(CHINA, ROME).grievances, 300);
    assert_eq!(s.cities().get(city).unwrap().weariness_amenities, 5);
    sim.execute(
        ROME,
        Command::Diplomacy(DiplomacyOrder::Denounce { target: CHINA }),
    )
    .unwrap();
    let mut campaign = resume(sim.state(), ROME, 21);
    campaign
        .execute(
            ROME,
            Command::Diplomacy(DiplomacyOrder::DeclareWarWithCause {
                target: CHINA,
                cause: WarCause::Reconquest,
            }),
        )
        .unwrap();
    assault(&mut campaign, ROME, city, 1);
    let s = campaign.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!((c.owner, c.population, c.loyalty_q8()), (ROME, 3, 50 * 256));
    assert!(s.pending_capture().is_none() && !c.occupied);
    assert!(!s.diplomacy().get(CHINA, ROME).occupies_original_city);
    // A reconquest has no warmonger multiplier. The district is not a
    // defending unit and always takes the foreign-land amount.
    assert_eq!(s.diplomacy().get(ROME, CHINA).weariness, 16);
    assert_eq!(s.diplomacy().get(CHINA, ROME).weariness, 432);

    let (r, ids) = stock_rules();
    let mut s = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut p = w.player_mut(CHINA).unwrap();
    p.set_current_tech(None);
    p.set_science_overflow_precise(0);
    drop(p);
    let before =
        economy::treasury::income_with_production(r, ids, w.state(), CHINA, |_, _, _, _| {});
    sim = resume(w.state(), ROME, 11);
    diplomacy::weariness::settle(&mut w, CHINA);
    economy::allocate_luxuries(r, &mut w, CHINA);
    let after =
        economy::treasury::income_with_production(r, ids, w.state(), CHINA, |_, _, _, _| {});
    assert!(after.science > before.science);
    let expected = diplomacy::loyalty::loyalty_per_turn_q8(
        r,
        w.state(),
        &SimRuntime::rebuild(w.state()),
        city,
    );
    sim.finish_activation(ROME, &mut Vec::new());
    let s = sim.state();
    assert_eq!(
        s.players().get(CHINA).unwrap().science_overflow_precise(),
        before.science * 25
    );
    assert_eq!(s.diplomacy().get(CHINA, ROME).weariness, 200);
    let c = s.cities().get(city).unwrap();
    assert_eq!(c.weariness_amenities, 0);
    assert_eq!(c.loyalty_q8(), 50 * 256 + 100 + expected);
    sim.runtime().verify_matches_rebuild(s).unwrap();
}

#[test]
fn equal_population_outposts_take_losses_in_acquisition_order_and_caps_shrink_at_peace() {
    let (mut sim, first) = declare();
    let mut state = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let second = outpost(&mut w);
    w.edit_city(second, |c| c.population = 6);
    sim = resume(w.state(), CHINA, 1);
    for id in [second, first] {
        assault(&mut sim, CHINA, id, 1);
        keep(&mut sim, CHINA, id);
    }
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    let capital = capital(w.state(), CHINA);
    let penalties = |s: &GameState| {
        [second, first, capital].map(|id| s.cities().get(id).unwrap().weariness_amenities)
    };
    w.change_weariness(CHINA, ROME, 2450 - 68);
    diplomacy::weariness::settle(&mut w, CHINA);
    assert_eq!(penalties(w.state()), [5, 1, 0]);
    // One city has lost two citizens since the previous allocation.
    w.edit_city(second, |c| c.population = 2);
    w.change_weariness(CHINA, ROME, 50);
    diplomacy::weariness::settle(&mut w, CHINA);
    assert_eq!(penalties(w.state()), [1, 5, 0]);
    w.change_weariness(CHINA, ROME, 2200);
    diplomacy::apply_make_peace(&mut w, CHINA, ROME);
    diplomacy::weariness::settle(&mut w, CHINA);
    assert_eq!(penalties(w.state()), [2, 3, 1]);
}

#[test]
fn new_war_penalty_hits_growth_and_production_before_the_next_tax_cycle() {
    let (r, ids) = stock_rules();
    let (sim, _) = declare();
    let mut s = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let id = capital(w.state(), CHINA);
    let item = ProductionItem::Building(ids.monument);
    economy::queue::place_order(
        r,
        &mut w,
        id,
        ProductionOrder {
            item,
            cost: 6000,
            progress: 0,
            fraction: 0,
        },
        false,
    );
    w.change_weariness(CHINA, ROME, 450);
    // The previous two luxuries lift the capital into the happy band.
    // With both gone, one loss leaves it content.
    w.edit_city(id, |c| c.luxury_amenities = 2);
    let before =
        economy::treasury::income_with_production(r, ids, w.state(), CHINA, |_, _, _, _| {});
    let mut sim = resume(w.state(), ROME, 1);
    diplomacy::weariness::settle(&mut w, CHINA);
    economy::allocate_luxuries(r, &mut w, CHINA);
    let mut production = 0;
    let after = economy::treasury::income_with_production(
        r,
        ids,
        w.state(),
        CHINA,
        |city, _, net, rate| {
            assert_eq!(city, id);
            assert_eq!(net, 0);
            production = rate;
        },
    );
    assert!(before.gold > after.gold);
    let food = economy::growth_forecast(r, w.state(), id).unwrap();
    assert!(food.change_q8 > 0);
    let balance = w.state().players().get(CHINA).unwrap().gold_precise();
    sim.finish_activation(ROME, &mut Vec::new());
    let s = sim.state();
    assert_eq!(
        s.players().get(CHINA).unwrap().gold_precise() - balance,
        before.gold * 25
    );
    let c = s.cities().get(id).unwrap();
    assert_eq!(c.weariness_amenities, 1);
    let order = c.active_order().unwrap();
    assert_eq!(
        i64::from(order.progress) * 64 + i64::from(order.fraction),
        production * 25
    );
    assert_eq!(
        i64::from(c.food_stored) * 64 + i64::from(c.food_fraction),
        food.change_q8 * 25
    );
    sim.runtime().verify_matches_rebuild(s).unwrap();
}

#[test]
fn martial_law_ends_at_cession_but_the_revolt_penalty_lasts_until_diplomacy() {
    let (mut sim, city) = occupied();
    let r = stock_rules().0;
    let loyalty = |s: &GameState| {
        diplomacy::loyalty::loyalty_per_turn_q8(r, s, &SimRuntime::rebuild(s), city)
    };
    let net = |s: &GameState| economy::city_net_amenities(r, s, city);
    let wartime = loyalty(sim.state());
    assert_eq!(net(sim.state()), -7);
    peace(&mut sim, city, CitySettlement::Cede);
    let s = sim.state();
    let ceded = loyalty(s);
    // Cession removes the garrison bonus and repeats 75 grievances.
    assert_eq!(wartime - ceded, 8 * 256 + 75 * 6);
    assert_eq!(net(s), -7);
    let before = economy::city_yields(r, s, city);
    let mut recovered = sim.snapshot();
    diplomacy::weariness::settle(
        &mut recovered.world_mut(&mut crate::SimRuntime::setup()),
        CHINA,
    );
    assert_eq!(net(&recovered), -2);
    assert_eq!(loyalty(&recovered) - ceded, 3 * 256);
    let after = economy::city_yields(r, &recovered, city);
    assert_eq!(before.food, after.food);
    assert!(before.production < after.production && before.science < after.science);
}

#[test]
fn unchanged_luxuries_and_one_recovered_amenity_restore_happy_growth() {
    let (r, ids) = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = capital(w.state(), CHINA);
    *w.player_mut(CHINA).unwrap().free_luxuries_mut() = vec![(ids.jeans, 1), (ids.toys, 1)];
    economy::allocate_luxuries(r, &mut w, CHINA);
    w.set_met(CHINA, ROME);
    w.change_weariness(CHINA, ROME, 600);
    diplomacy::weariness::settle(&mut w, CHINA);
    assert_eq!(economy::city_net_amenities(r, w.state(), city), 2);
    let content = economy::growth_forecast(r, w.state(), city).unwrap();
    let mut sim = resume(w.state(), ROME, 1);
    diplomacy::weariness::settle(&mut w, CHINA);
    assert_eq!(economy::city_net_amenities(r, w.state(), city), 3);
    let happy = economy::growth_forecast(r, w.state(), city).unwrap();
    assert_eq!(content.surplus_q8, happy.surplus_q8);
    assert_eq!(happy.change_q8, content.change_q8 * 281 / 256);
    assert!(happy.change_q8 > content.change_q8);
    sim.finish_activation(ROME, &mut Vec::new());
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(
        i64::from(c.food_stored) * 64 + i64::from(c.food_fraction),
        happy.change_q8 * 25
    );
}
mod galley;
mod history;

mod age_transfers;

#[test]
fn repeated_duel_recapture_replaces_the_ledger_before_negotiated_cession() {
    use crate::state::diplomacy::GrievanceReason::*;
    use diplomacy::deals::Order;
    let (mut sim, city) = declare();
    assault(&mut sim, CHINA, city, 1);
    keep(&mut sim, CHINA, city);
    let name = sim.state().cities().get(city).unwrap().name.clone();
    for seat in [CHINA, ROME] {
        assert_eq!(
            sim.state().players().get(seat).unwrap().city_captured_turn,
            Some(1)
        );
    }
    sim = resume(sim.state(), ROME, 2);
    assault(&mut sim, ROME, city, 1);
    assert!(sim.state().pending_capture().is_none());
    let c = sim.state().cities().get(city).unwrap();
    assert!(!c.occupied && c.occupation_grievances.is_empty());
    assert_eq!(
        sim.state().players().get(ROME).unwrap().city_captured_turn,
        Some(1)
    );
    sim = resume(sim.state(), CHINA, 3);
    assault(&mut sim, CHINA, city, 1);
    keep(&mut sim, CHINA, city);
    assert!(sim.state().congress().emergencies.is_empty());
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.occupation_grievances, [(ROME, 75)]);
    sim = resume(sim.state(), CHINA, 11);
    let terms = diplomacy::conquest::peace_terms(sim.state(), CHINA, ROME).unwrap();
    assert_eq!(terms.peace.as_ref().unwrap().len(), 1);
    sim.execute(CHINA, Command::Deal(Order::Offer { to: ROME, terms }))
        .unwrap();
    sim = resume(sim.state(), ROME, 11);
    let mut replay = resume(sim.state(), ROME, 11);
    let accept = Command::Deal(Order::Accept { from: CHINA });
    assert_eq!(
        sim.execute(ROME, accept.clone()).unwrap(),
        replay.execute(ROME, accept).unwrap()
    );
    assert_eq!(sim.state(), replay.state());
    let ledger = sim
        .state()
        .diplomacy()
        .grievance_log(CHINA, ROME)
        .map(|e| (e.turn, e.reason.clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        ledger,
        [
            (1, WarDeclared),
            (1, CityOccupied(name.clone())),
            (3, CityOccupied(name.clone())),
            (11, CityCeded(name))
        ]
    );
}

#[test]
fn research_queues_survive_pending_capture_and_restored_resolution() {
    use crate::{CommandError, Obligation, ProgressionOrder, ResearchMode, ResearchSelection};
    let (mut sim, city) = declare();
    let i = sim.stock_ids();
    let techs = vec![i.pottery, i.writing];
    let civics = vec![i.c_code_of_laws, i.c_foreign_trade];
    let orders = [
        Command::Progression(ProgressionOrder::QueueTech {
            selection: ResearchSelection::Path(techs.clone()),
            mode: ResearchMode::Exclusive,
        }),
        Command::Progression(ProgressionOrder::QueueCivic {
            selection: ResearchSelection::Path(civics.clone()),
            mode: ResearchMode::Exclusive,
        }),
    ];
    for order in &orders {
        sim.execute(CHINA, order.clone()).unwrap();
    }
    assault(&mut sim, CHINA, city, 1);
    for order in orders {
        assert_eq!(
            sim.execute(CHINA, order),
            Err(CommandError::PendingObligation(Obligation::ResolveCapture(
                city
            )))
        );
    }
    keep(&mut sim, CHINA, city);
    let p = sim.state().players().get(CHINA).unwrap();
    assert!(p.tech_queue().eq(techs));
    assert!(p.civic_queue().eq(civics));
}
