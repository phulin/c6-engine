//! Seed-one Duel boundaries from the Linux XP2 all-DLC opening trace.
//! The roster, research, agendas and timeline use the observed draws in
//! collection order. The map and sight fixtures are simulator regressions.
use super::*;
use crate::Simulator;
use c6_core::StockRng;
use c6_rules::{CityState, GreatPersonClass, Leader, OpeningAgenda, TerritoryClass, stock_rules};

const LEADERS: [Leader; 2] = [Leader::Trajan, Leader::QinShiHuang];

fn at(rng: StockRng) -> (u32, u32) {
    (rng.call_count(), rng.seed())
}

#[test]
fn duel_roster_and_future_columns_use_collection_order_before_agendas() {
    use CityState::*;
    let minors = CityStateSelection::default();
    let content = c6_rules::Content::INSTALLED;
    let pool = content.city_states().collect::<Vec<_>>();
    // The Vikings rows precede XP1. Lisbon and Jakarta, among others,
    // retain their base collection positions under their new names.
    assert_eq!(
        pool,
        [
            Brussels,
            BuenosAires,
            Geneva,
            Hattusa,
            HongKong,
            BandarBrunei,
            Jerusalem,
            Kabul,
            Kandy,
            Kumasi,
            LaVenta,
            Mogadishu,
            MohenjoDaro,
            NanMadol,
            Preslav,
            Valletta,
            Vilnius,
            Yerevan,
            Zanzibar,
            Auckland,
            Antananarivo,
            Armagh,
            Granada,
            Muscat,
            Mitla,
            Venice,
            Anshan,
            Akkad,
            Bologna,
            Cahokia,
            Cardiff,
            Fez,
            MexicoCity,
            Nazca,
            Ngazargamu,
            RapaNui,
            Caguana,
            Hunza,
            Lahore,
            Singapore,
            Taruga,
            VaticanCity,
            Ayutthaya,
            Chinguetti,
            Johannesburg,
            Nalanda,
            Samarkand,
            Wolin
        ]
    );
    let mut rng = StockRng::from_seed(1);
    // RandomCityStates consumes the full pool even with no configured seats.
    // Explicit random seats use that first shuffle directly.
    let explicit = CityStateSelection {
        seats: &[None, None],
        ..minors
    };
    assert_eq!(
        explicit.resolve_slots(content, 2, &mut rng).unwrap().0,
        [pool[12], pool[28]]
    );
    assert_eq!(at(rng), (48, 3025925713));
    // The count-only resolver adds participants from a fresh second shuffle.
    let mut rng = StockRng::from_seed(1);
    assert_eq!(
        minors.resolve_slots(content, 2, &mut rng).unwrap().0,
        [pool[42], pool[18]]
    );
    assert_eq!(at(rng), (96, 2077067425));
    let r = stock_rules();
    let neutral = generate(Default::default()).unwrap();
    assert!(
        neutral
            .players()
            .iter()
            .all(|(_, p)| p.opening_agenda.is_none())
    );
    // Leaderless majors still name the ocean, a river and a volcano.
    let hazards = &neutral.climate().disasters;
    assert_eq!(
        hazards.rivers.iter().filter(|r| r.name.is_named()).count(),
        1
    );
    assert_eq!(
        hazards
            .volcanoes
            .iter()
            .filter(|v| v.name.is_named())
            .count(),
        1
    );
    assert_eq!(
        neutral
            .board()
            .territories()
            .iter()
            .filter(|t| t.name.is_some())
            .count(),
        1
    );
    assert_eq!(at(neutral.rng().gameplay), (908, 2226093429));
    let tree = neutral.research().unwrap();
    // Civics end at 115 and techs at 137. Six diplomacy blackboards
    // initialize and reset before the first agenda, ending at 905.
    let rows = |nodes: &[crate::state::research::Node], keys: Vec<&'static str>| {
        nodes
            .iter()
            .map(|n| {
                let mut parents = n.prereqs.iter_ones().map(|i| keys[i]).collect::<Vec<_>>();
                parents.sort_unstable();
                (keys[n.index as usize], n.cost, parents)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rows(
            &tree.civics,
            r.civics.iter().map(|d| d.key.as_str()).collect()
        ),
        [
            ("information_warfare", 3200, vec!["near_future_governance"]),
            ("cultural_hegemony", 3200, vec!["near_future_governance"]),
            (
                "global_warming_mitigation",
                3300,
                vec!["information_warfare"]
            ),
            ("smart_power_doctrine", 3300, vec!["cultural_hegemony"]),
            ("exodus_imperative", 3300, vec!["cultural_hegemony"]),
            (
                "future_civic",
                3500,
                vec![
                    "exodus_imperative",
                    "global_warming_mitigation",
                    "smart_power_doctrine"
                ]
            ),
        ]
    );
    assert_eq!(
        rows(
            &tree.techs,
            r.techs.iter().map(|d| d.key.as_str()).collect()
        ),
        [
            ("seasteads", 2200, vec!["robotics"]),
            ("advanced_ai", 2200, vec!["nanotechnology"]),
            ("advanced_power_cells", 2200, vec!["nuclear_fusion"]),
            ("cybernetics", 2300, vec!["seasteads"]),
            ("smart_materials", 2300, vec!["advanced_power_cells"]),
            ("predictive_systems", 2300, vec!["advanced_ai"]),
            ("offworld_mission", 2500, vec!["smart_materials"]),
            ("future_tech", 2600, vec!["offworld_mission"]),
        ]
    );
}

#[test]
fn duel_opening_agendas_and_first_major_sight_precede_the_timeline() {
    let mut state = generate(crate::MatchConfig {
        roster: crate::Roster {
            leaders: &LEADERS,
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        state
            .players()
            .iter()
            .map(|(_, p)| p.opening_agenda)
            .collect::<Vec<_>>(),
        [
            Some(OpeningAgenda::StandingArmy),
            Some(OpeningAgenda::Sympathizer),
            None,
            None,
            None,
            None
        ]
    );
    // The first two random slots take calls 906–907. Rome names the ocean,
    // then the exposed hazards complete the three first-sight draws.
    assert_eq!(at(state.rng().gameplay), (910, 3747147131));
    let b = state.board();
    assert_eq!(
        b.territories().iter().filter(|t| t.name.is_some()).count(),
        1
    );
    for p in [610, 743, 828] {
        let t = b.territory(PlotId::new(p)).unwrap();
        assert_eq!(
            (t.class, t.name),
            (TerritoryClass::Ocean, Some((4, PlayerId::new(0))))
        );
    }
    assert!(!b.territory(PlotId::new(361)).unwrap().nameable);
    let d = &state.climate().disasters;
    assert_eq!(
        d.rivers
            .iter()
            .filter(|n| n.name.is_named())
            .map(|n| n.id)
            .collect::<Vec<_>>(),
        [1]
    );
    // Plot 428 was only seen by the minor.
    assert_eq!(
        d.volcanoes
            .iter()
            .map(|n| (n.plot.index(), n.name.is_named()))
            .collect::<Vec<_>>(),
        [(428, false), (451, true)]
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for p in [610, 743, 828, 451] {
        geography::discover(&mut w, PlayerId::new(1), PlotId::new(p));
    }
    assert_eq!(at(state.rng().gameplay), (910, 3747147131));

    let sim = Simulator::new_stock(crate::MatchConfig {
        roster: crate::Roster {
            leaders: &LEADERS,
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let s = sim.state();
    let offers = GreatPersonClass::TIMELINE
        .into_iter()
        .map(|class| {
            let offer = s.great_people().offer(class).unwrap();
            (offer.person.definition().unwrap().key, offer.cost)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        offers,
        [
            ("boudica", 60),
            ("gaius_duilius", 60),
            ("isidore_of_miletus", 120),
            ("zhang_qian", 60),
            ("siddhartha_gautama", 60),
            ("hypatia", 60),
            ("bhasa", 60),
            ("donatello", 240),
            ("ludwig_van_beethoven", 420)
        ]
    );
    assert_eq!(at(s.rng().gameplay), (919, 1541861808));
    let bytes = serde_json::to_vec(s).unwrap();
    let saved = Simulator::from_snapshot(serde_json::from_slice(&bytes).unwrap());
    assert_eq!(at(saved.state().rng().gameplay), (919, 1541861808));
    assert_eq!(saved.state().board().territories(), s.board().territories());
}

#[test]
fn duel_map_units_and_sight_regression() {
    let sim = Simulator::new_stock(crate::MatchConfig {
        roster: crate::Roster {
            leaders: &LEADERS,
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let s = sim.state();
    let b = s.board();
    let r = sim.rules();
    assert_eq!(at(s.rng().map), (346424, 3951857033));
    // Linux XP2 all-DLC standard-a and standard-b, pre-action unit v28
    // and map v4 visibility records. Recheck via scripts/native/map_replay.py.
    let seats: &[(&[(&str, usize)], &[usize])] = &[
        (
            &[("settler", 741), ("warrior", 740)],
            &[
                607, 610, 653, 654, 655, 694, 695, 696, 697, 698, 699, 738, 739, 740, 741, 742,
                743, 744, 782, 783, 784, 785, 786, 787, 828, 829, 830, 831, 871, 872, 873, 874,
            ],
        ),
        (
            &[("settler", 494), ("warrior", 493)],
            &[
                361, 362, 404, 405, 406, 448, 449, 450, 451, 452, 453, 491, 492, 493, 494, 495,
                496, 497, 536, 537, 538, 539, 540, 541, 580, 581, 582, 583, 584, 627, 628,
            ],
        ),
        (
            &[("settler", 516), ("warrior", 515), ("warrior", 560)],
            &[
                383, 386, 427, 428, 429, 430, 471, 472, 473, 474, 475, 513, 514, 515, 516, 517,
                518, 519, 558, 559, 560, 561, 562, 563, 602, 603, 604, 605, 606, 647, 648, 650,
            ],
        ),
        (
            &[("settler", 501), ("warrior", 500), ("warrior", 545)],
            &[
                370, 371, 412, 413, 414, 415, 455, 456, 457, 458, 459, 460, 498, 499, 500, 501,
                502, 503, 504, 543, 544, 545, 546, 547, 548, 588, 589, 590, 591, 633, 634, 635,
            ],
        ),
        (&[], &[]),
        (&[], &[]),
    ];
    assert_eq!(s.players().iter().count(), seats.len());
    for ((_, p), &(units, sight)) in s.players().iter().zip(seats) {
        assert_eq!(p.start_plot.map(|p| p.index()), units.first().map(|u| u.1));
        assert_eq!(
            p.units
                .iter()
                .map(|&id| {
                    let u = s.units().get(id).unwrap();
                    assert_eq!((u.hp, u.fortified_turns, u.charges), (100, 0, 0));
                    assert_eq!((u.movement.q8(), u.attacks_remaining), (512, 1));
                    (r.unit(u.kind).key.as_str(), u.plot.index())
                })
                .collect::<Vec<_>>(),
            units
        );
        assert_eq!(p.visible.iter_ones().collect::<Vec<_>>(), sight);
        if p.kind == PlayerKind::FreeCities {
            assert!(p.discovered.iter_ones().eq(0..b.plot_count()));
        } else {
            assert!(p.visible == p.discovered);
        }
    }
    let mut villages = vec![];
    let mut wonders = vec![];

    let mut hash = [2166136261u32; 7];
    let mut resources = vec![vec![]; r.resources.len()];
    for i in 0..b.plot_count() {
        let p = PlotId::from_index(i);
        let (river, cliff) = b.edge_masks(p);
        if b.has_village(p) {
            villages.push(i)
        }
        if let Some(k) = b.natural_wonder(p) {
            wonders.push((i, r.natural_wonders[k.index()].name.as_str()))
        }
        if let Some(k) = b.resource(p) {
            resources[k.index()].push(i)
        }
        for (n, v) in [
            b.terrain(p) as u32 + 256 * u32::from(b.is_hills(p)),
            b.feature(p) as u32,
            river.into(),
            cliff.into(),
            b.lowland(p).map_or(0, |l| l as u32 + 1),
            b.continent(p).into(),
            u32::from(b.has_fresh_water(p)),
        ]
        .into_iter()
        .enumerate()
        {
            hash[n] = (hash[n] ^ v).wrapping_mul(16777619);
        }
    }

    assert_eq!(
        hash,
        [
            792379929, 1155515994, 3196037730, 3423451831, 3633176118, 3453894324, 1325854752
        ]
    );
    assert_eq!(villages, [98, 191, 271, 284, 343, 577, 733, 772]);
    assert_eq!(
        wonders,
        [(280, "Matterhorn"), (601, "Pamukkale"), (646, "Pamukkale")]
    );
    let deposits: &[(&str, &[usize])] = &[
        ("wheat", &[320, 386, 419, 429, 510, 555, 642, 670, 672, 943]),
        ("cattle", &[328, 372, 453, 638, 692, 896]),
        ("stone", &[238, 368, 402, 446, 491, 535, 543, 562, 600, 901]),
        ("iron", &[227, 771, 777, 860]),
        ("horses", &[450, 539, 589, 624, 864]),
        ("niter", &[414, 427, 719, 894]),
        (
            "fish",
            &[
                53, 55, 211, 213, 295, 333, 346, 382, 487, 620, 655, 700, 709, 910, 997, 1038,
                1123, 1124,
            ],
        ),
        ("coal", &[318, 537, 635, 903]),
        ("oil", &[190, 330, 399, 584, 781, 812]),
        ("uranium", &[147, 548]),
        ("aluminum", &[519, 604, 824]),
        ("copper", &[422, 500, 647, 1078]),
        ("deer", &[389, 468, 514, 783]),
        ("bananas", &[533, 551, 609, 631]),
        (
            "crabs",
            &[
                95, 101, 102, 149, 223, 267, 298, 522, 707, 785, 801, 830, 892, 936, 1032,
            ],
        ),
        ("rice", &[553, 676, 723, 724, 810, 854]),
        ("sheep", &[694, 774, 993, 1035]),
        ("maize", &[230, 404, 417, 465, 807, 862]),
        ("incense", &[232, 279, 407, 505, 713, 726]),
        ("salt", &[300, 687, 729, 846, 950, 990]),
        ("silver", &[143, 410, 477, 683, 758, 760]),
        ("tobacco", &[236, 316, 325, 431, 607, 697]),
        ("turtles", &[240, 269, 313, 666, 755, 842, 888]),
    ];
    assert_eq!(
        r.resources
            .iter()
            .zip(&resources)
            .filter(|(_, locs)| !locs.is_empty())
            .map(|(row, locs)| (row.key.as_str(), locs.as_slice()))
            .collect::<Vec<_>>(),
        deposits
    );
}
