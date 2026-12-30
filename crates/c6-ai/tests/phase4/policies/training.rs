use super::*;
use c6_core::UnitKind;
use c6_rules::{Channel, Era, GameSpeed, MilitaryFormation, TargetKind, UnitClass};
use c6_sim::modifiers::{self, EvalContext};
use c6_sim::state::ProductionItem::{self, Unit as Train};

fn bonus(w: &WorldMut<'_>, city: CityId, item: ProductionItem) -> i32 {
    let mut ctx = EvalContext::for_city(A, city);
    ctx.unit.target = item.unit();
    ctx.city.production = Some(item);
    modifiers::sum_i32(
        stock_rules(),
        w.state(),
        TargetKind::City,
        Channel::UnitProductionPercent,
        &ctx,
    )
}

fn equip(w: &mut WorldMut<'_>, key: &str) {
    let kind = stock_rules()
        .policies
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind;
    let mut p = w.player_mut(A).unwrap();
    p.active_policies_mut().clear();
    p.active_policies_mut().push(kind);
}

#[test]
fn training_policy_rows_cover_only_the_stock_class_and_era_pairs() {
    use UnitClass::*;
    // Each bit denotes one XP2 EraType argument, from Ancient through Information.
    let infantry = &[Melee, AntiCavalry, Ranged][..];
    let cavalry = &[LightCavalry, HeavyCavalry][..];
    let fleet = &[NavalMelee, NavalRaider, NavalRanged][..];
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        for (card, classes, eras, amount) in [
            ("agoge", infantry, 0x03, 50),
            ("feudal_contract", infantry, 0x0f, 50),
            ("grande_armee", infantry, 0x3f, 50),
            ("military_first", infantry, 0xff, 50),
            ("maneuver", cavalry, 0x03, 50),
            ("chivalry", cavalry, 0x1f, 50),
            ("lightning_warfare", cavalry, 0xff, 50),
            ("maritime_industries", fleet, 0x03, 100),
            ("press_gangs", fleet, 0x1f, 100),
            ("international_waters", fleet, 0xff, 100),
            ("letters_of_marque", &[NavalRaider], 0xff, 100),
            ("defense_of_motherland", &[Support], 0xe0, 100),
            (
                "strategic_air_force",
                &[AirFighter, AirBomber, NavalCarrier],
                0xc0,
                50,
            ),
        ] {
            equip(w, card);
            for d in &r.units {
                let class = d.promotion_class;
                let era = d
                    .prereq_tech
                    .map(|t| r.tech(t).era)
                    .or_else(|| d.prereq_civic.map(|c| r.civic(c).era))
                    .unwrap_or(Era::Classical);
                let mask = match class {
                    AirFighter | AirBomber => 0x80,
                    Ranged if card != "agoge" => eras & !0x02,
                    _ => eras,
                };
                let expected = if classes.contains(&class) && mask & (1 << era as u8) != 0 {
                    amount
                } else {
                    0
                };
                assert_eq!(bonus(w, city, Train(d.kind)), expected, "{card} {}", d.key);
            }
        }
    });
}

#[test]
fn direct_type_bonuses_do_not_follow_the_broad_combat_role() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let train = |key: &str| Train(r.units.iter().find(|d| d.key == key).unwrap().kind);
        let carrier = train("aircraft_carrier");
        equip(w, "military_first");
        for key in [
            "giant_death_robot",
            "warrior_monk",
            "lahore_nihang",
            "scythian_horse_archer",
        ] {
            assert_eq!(bonus(w, city, train(key)), 0, "{key}");
        }
        assert_eq!(
            bonus(
                w,
                city,
                ProductionItem::Formation {
                    kind: UnitKind::Warrior,
                    rank: MilitaryFormation::Corps
                }
            ),
            50
        );
        equip(w, "future_victory_domination");
        assert_eq!(bonus(w, city, train("giant_death_robot")), 50);
        assert_eq!(bonus(w, city, Train(UnitKind::Warrior)), 0);
        equip(w, "machiavellianism");
        assert_eq!(bonus(w, city, Train(UnitKind::Spy)), 50);
        assert_eq!(bonus(w, city, Train(UnitKind::Builder)), 0);
        equip(w, "international_waters");
        assert_eq!(bonus(w, city, carrier), 0);
        equip(w, "strategic_air_force");
        assert_eq!(bonus(w, city, carrier), 50);
        for key in ["biplane", "fighter", "bomber", "american_p51"] {
            assert_eq!(bonus(w, city, train(key)), 0, "{key}");
        }
        for key in ["jet_fighter", "jet_bomber"] {
            assert_eq!(bonus(w, city, train(key)), 50, "{key}");
        }
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            economy::production_turns(r, w.state(), c, carrier, 100),
            Some(360)
        );
    });
}

#[test]
fn era_less_training_uses_start_chronology_but_forge_checks_prerequisites() {
    let r = stock_rules();
    let forge = r
        .beliefs
        .iter()
        .find(|b| b.key == "god_of_the_forge")
        .unwrap()
        .id;
    for (era, agoge, contract) in [
        (Era::Ancient, 50, 0),
        (Era::Classical, 0, 50),
        (Era::Information, 0, 0),
    ] {
        let mut state = GameState::new_at_era(
            1,
            1,
            500,
            Board::new(24, 8, false, Terrain::Grassland),
            r.wonders.len(),
            GameSpeed::Standard,
            era,
            false,
        );
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.add_player(Player::new(
            PlayerId::NONE,
            "Major".into(),
            PlayerKind::Major,
            192,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
        let city = found(&mut w, A, 4);
        for (card, n) in [("agoge", agoge), ("feudal_contract", contract)] {
            equip(&mut w, card);
            assert_eq!(bonus(&w, city, Train(UnitKind::Slinger)), n);
            assert_eq!(bonus(&w, city, Train(UnitKind::Archer)), 50);
        }
        let mut p = w.player_mut(A).unwrap();
        p.active_policies_mut().clear();
        p.set_pantheon(Some(forge));
        for (kind, n) in [
            (UnitKind::Slinger, 25),
            (UnitKind::BatteringRam, 25),
            (UnitKind::Builder, 0),
            (UnitKind::MilitaryEngineer, 0),
        ] {
            assert_eq!(bonus(&w, city, Train(kind)), n);
        }
    }
}
