use super::*;
use crate::WorldMut;
use crate::progression::works;
use crate::state::{MomentKey, ProductionItem};
use c6_rules::works::Product;

fn merchant(w: &mut WorldMut<'_>, plot: PlotId, key: &str, turn: u32) -> UnitId {
    let owner = PlayerId::new(0);
    let person = c6_rules::great_people::individuals()
        .find(|(_, d)| d.key == key)
        .unwrap()
        .0;
    let unit = world::spawn_unit(
        w,
        owner,
        w.rules().great_people_units[GreatPersonClass::Merchant as usize].unwrap(),
        plot,
        None,
    );
    w.great_people_mut()
        .past
        .push(crate::state::great_people::Past {
            person,
            turn,
            cost: 120,
            recipient: Some((owner, unit)),
        });
    w.edit_unit(unit, |u| {
        u.charges = person.definition().unwrap().action_charges
    });
    unit
}

pub(super) fn follow_on(r: &CompiledRules, mut state: GameState) {
    let owner = PlayerId::new(0);
    let mode = r.industry.as_ref().unwrap();
    let corp = mode.corporation;
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let tobacco = PlotId::new(3234);
    let silver = PlotId::new(3908);
    let irene = merchant(&mut w, tobacco, "irene_of_athens", 118);
    let piero = merchant(&mut w, silver, "piero_de_bardi", 133);
    let site = |s: &GameState, u| economy::can_build_improvement(r, s, owner, u, corp);
    for unit in [irene, piero] {
        assert_eq!(
            site(w.state(), unit),
            Err("missing prerequisite technology")
        );
        let u = w.state().units().get(unit).unwrap();
        assert_eq!((u.build_charges(r), u.charges), (1, 1));
        assert!(
            economy::projected_improvement_site(r, w.state(), owner, u.plot, corp, None, true)
                .is_err()
        );
    }
    // Everything below requires a change from the submitted state.
    w.player_mut(owner)
        .unwrap()
        .complete_tech(r.improvement(corp).prereq_tech.unwrap());
    assert!(economy::improvement_site(r, w.state(), owner, PlotId::new(788), corp).is_err());
    assert!(economy::improvement_site(r, w.state(), owner, PlotId::new(3993), corp).is_err());
    w.damage_improvement(silver);
    assert!(site(w.state(), piero).is_err());
    w.set_improvement_pillaged(silver, false);
    for (unit, p) in [(irene, tobacco), (piero, silver)] {
        assert_eq!(site(w.state(), unit), Ok(p));
        let base = economy::plot_yields(r, w.state(), p, Some(owner));
        economy::apply_build_improvement(&mut w, unit, p, corp);
        assert_eq!(w.state().board().improvement(p), Some(corp));
        assert!(w.state().units().get(unit).is_none());
        assert_eq!(
            economy::plot_yields(r, w.state(), p, Some(owner)),
            base + Yields::whole(2, 8, 2, 0, 0, 0)
        );
    }
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::Corporation))
    );
    let bonus =
        economy::luxuries::monopolies::bonus(r, w.state(), w.state().players().get(owner).unwrap());
    assert_eq!((bonus.gold, bonus.tourism_percent), (80, 231));
    crate::progression::great_people::settle_great_people(&mut w, owner);
    assert_eq!(
        w.state().players().get(owner).unwrap().gp_earned[GreatPersonClass::Merchant as usize],
        300
    );
    let origin = w.state().board().city_owner(silver).unwrap();
    let other = w.state().board().city_owner(tobacco).unwrap();
    let mut ctx = EvalContext::for_city(owner, other);
    ctx.unit.target = Some(c6_core::UnitKind::Galley);
    assert_eq!(
        modifiers::production_bonus_q8(r, w.state(), Channel::UnitProductionPercent, &ctx),
        152 // +76 -77 +153
    );
    let gold = |s: &GameState, id| {
        modifiers::sum_yields(
            r,
            s,
            TargetKind::City,
            Channel::LocalYieldPercent,
            &EvalContext::for_city(owner, id),
        )
        .gold
    };
    assert_eq!(gold(w.state(), origin), 50);
    assert_eq!(mode.products.len(), 28);
    let project = mode
        .products
        .iter()
        .find(|(_, _, k)| *k == Product::Silver)
        .unwrap()
        .0;
    let item = ProductionItem::Project(project);
    let can = |s: &GameState, id| economy::can_produce(r, s, id, item);
    assert_eq!(r.project(project).cost, 500);
    assert!(can(w.state(), origin).is_err());
    for (city, key) in [(other, "seaport"), (origin, "stock_exchange")] {
        let building = r.available_buildings().find(|b| b.key == key).unwrap();
        assert_eq!(building.work_slots, 3);
        w.add_city_building(city, building.kind);
    }
    assert!(can(w.state(), other).is_err());
    w.damage_improvement(silver);
    assert_eq!(gold(w.state(), origin), 0);
    assert!(can(w.state(), origin).is_err());
    w.set_improvement_pillaged(silver, false);
    for n in 1..=5 {
        can(w.state(), origin).unwrap();
        economy::complete_item(&mut w, origin, item);
        assert_eq!(
            w.state().available_products(Product::Silver).count_ones(),
            5 - n
        );
        let c = w.state().cities().get(origin).unwrap();
        assert_eq!(c.works.len(), n.min(3) as usize);
        assert_eq!(gold(w.state(), origin), 75);
    }
    assert!(can(w.state(), origin).is_err());
    assert_eq!(gold(w.state(), other), 25);
    for (city, count) in [(origin, 3), (other, 2)] {
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            works::output(c),
            (Yields::whole(0, 0, 6 * count, 0, 0, 0), count)
        );
    }
    let encoded = serde_json::to_vec(w.state()).unwrap();
    let restored: GameState = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(restored.available_products(Product::Silver), 0);
    w.edit_works(origin, |works| works.clear());
    assert_eq!(gold(w.state(), origin), 50);
    assert!(can(w.state(), origin).is_err());
}

#[test]
fn corporation_takeover_and_transfer() {
    let r = enabled();
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_with_rules(&r, &mut context);
    w.runtime_mut()
        .collect_notices_for(c6_core::PlayerId::new(0));
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    let mode = r.industry.as_ref().unwrap();
    let corp = mode.corporation;
    let k = resource(&r, "cocoa");
    for (owner, center, plots, kind) in [
        (a, 2057, [1972, 2058, 2056], mode.kind),
        (b, 2482, [2483, 2481, 2398], corp),
    ] {
        let city = lifecycle::apply_found_city(
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
        for (i, index) in plots.into_iter().enumerate() {
            let p = PlotId::new(index);
            if w.state().board().city_owner(p) != Some(city) {
                w.claim_plot_for_city(city, p);
            }
            w.set_resource(p, k);
            w.set_improvement(
                p,
                if i == 0 {
                    kind
                } else {
                    c6_core::ImprovementKind::Plantation
                },
            );
        }
    }
    let p = PlotId::new(1972);
    let rival = PlotId::new(2483);
    let city = w.state().board().city_owner(p).unwrap();
    w.player_mut(a)
        .unwrap()
        .complete_tech(r.improvement(corp).prereq_tech.unwrap());
    let unit = merchant(&mut w, p, "marcus_licinius_crassus", 1);
    let can = |s: &GameState| economy::can_build_improvement(&r, s, a, unit, corp);
    assert!(can(w.state()).is_err());
    let construction = |w: &mut WorldMut<'_>| {
        crate::progression::constructed_improvement(w, PlotId::new(2058));
        w.runtime_mut().take_notices().into_iter().filter(|d|matches!(d,crate::Notice::EnterpriseOpportunity {  resource, opportunity:crate::state::reports::EnterpriseOpportunity::Takeover } if *resource==k)).count()
    };
    assert_eq!(construction(&mut w), 0);
    w.damage_improvement(PlotId::new(2481));
    assert_eq!(construction(&mut w), 1);
    assert_eq!(can(w.state()), Ok(p));
    w.edit_unit(unit, |u| u.charges = 2);
    assert!(can(w.state()).is_err());
    w.edit_unit(unit, |u| u.charges = 3);
    economy::apply_build_improvement(&mut w, unit, p, corp);
    assert!(w.state().units().get(unit).is_none());
    assert_eq!(w.state().board().improvement(rival), None);
    let growth = |s: &GameState, owner| {
        modifiers::sum_i32(
            &r,
            s,
            TargetKind::City,
            Channel::GrowthPercent,
            &EvalContext::for_city(owner, city),
        )
    };
    let ticks = |s: &GameState, plot| {
        let c = s.cities().get(s.board().city_owner(plot).unwrap()).unwrap();
        economy::other_growth_q8(&r, s, c)
    };
    assert_eq!(growth(w.state(), a), 40);
    assert_eq!(ticks(w.state(), p), 101);
    assert_eq!(ticks(w.state(), rival), -1);
    w.damage_improvement(p);
    assert_eq!(ticks(w.state(), p), -2);
    lifecycle::ownership::transfer(&mut w, city, b, 50);
    assert_eq!(w.state().board().improvement(p), Some(corp));
    assert!(!w.state().history().contains(&(b, MomentKey::Corporation)));
    assert_eq!(growth(w.state(), b), 0);
    let h = economy::city_housing(&r, w.state(), city);
    w.set_improvement_pillaged(p, false);
    assert_eq!(growth(w.state(), b), 40);
    // The new owner also sees one grant and removal during restoration.
    assert_eq!(ticks(w.state(), p), 101);
    assert_eq!(economy::city_housing(&r, w.state(), city), h + 6);
}
