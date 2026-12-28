//! T221 closing accounts, separate from earlier postings and worker trials.
use super::*;
use c6_rules::ResourceClass::{Bonus, Luxury};
use c6_state::diplomacy::{Deal, Terms};

#[test]
#[ignore = "requires GOTM 227 C6_GOTM_JSON"]
fn gotm_227_imported_resources() {
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let mut cities = Vec::new();
    for c in pair["cities"].as_array().unwrap() {
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(num(&c["plot"])),
            String::new(),
        );
        w.edit_city(id, |city| city.population = num(&c["pop"]) as u16);
        cities.push((num(&c["id"]), id));
    }
    let minors = pair["minor_imports"].as_array().unwrap();
    let mut hosts = Vec::new();
    for (n, row) in minors.iter().enumerate() {
        let owner = w.add_player(Player::new(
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
        assert_eq!(owner.index(), n + 8);
        let city = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(num(&row["center"])),
            String::new(),
        );
        hosts.push(city);
        // Include virtual tokens once, without replaying the appointments.
        for (j, count) in row["tokens"].as_array().unwrap().iter().enumerate() {
            if num(count) > 0 {
                let major = PlayerId::new(j as u32);
                w.set_met(major, owner);
                w.add_envoys(major, owner, num(count) as u16);
            }
        }
        let patron = w.state().suzerain(owner).map_or(-1, |p| p.index() as i32);
        assert_eq!(row["patron"], patron);
    }
    for (n, p) in pair["end"]["plots"].as_array().unwrap().iter().enumerate() {
        let (Some(name), Some(owner)) = (p["r"].as_str(), p["saved_owner"].as_u64()) else {
            continue;
        };
        let city = match owner {
            0 => {
                cities
                    .iter()
                    .find(|(local, _)| p["oc"] == *local)
                    .unwrap()
                    .1
            }
            8..=19 => hosts[owner as usize - 8],
            _ => continue,
        };
        let Some(def) = r.resources.iter().find(|d| {
            name.trim_start_matches("RESOURCE_")
                .eq_ignore_ascii_case(&d.key)
                && matches!(d.class, Bonus | Luxury)
        }) else {
            continue;
        };
        let site = PlotId::new(n as u32);
        w.transfer_territory(city, site);
        w.set_resource(site, def.kind);
        if let Some(key) = p["im"].as_str() {
            let imp = r
                .improvements
                .iter()
                .find(|d| {
                    key.trim_start_matches("IMPROVEMENT_")
                        .eq_ignore_ascii_case(&d.key)
                })
                .unwrap();
            w.set_improvement(site, imp.kind);
            w.set_improvement_pillaged(site, p["p"] == true);
        }
    }
    economy::reconcile_luxury_amenities(r, &mut w);
    let name = |k| format!("RESOURCE_{}", r.resource(k).key.to_ascii_uppercase());
    let mut terms = Terms::default();
    let mut imported = 0;
    for d in r
        .resources
        .iter()
        .filter(|d| matches!(d.class, Bonus | Luxury))
    {
        let key = name(d.kind);
        let mut transferred = 0;
        for (n, row) in minors.iter().enumerate() {
            let p = w
                .state()
                .players()
                .get(PlayerId::new((8 + n) as u32))
                .unwrap();
            let owned = p
                .allocation_resources
                .iter()
                .find(|b| b.kind == d.kind)
                .map_or(0, |b| b.owned);
            assert_eq!(
                i64::from(owned),
                row["balances"][&key][0].as_i64().unwrap_or_default(),
                "{n} {key}"
            );
            if row["patron"] == 0 {
                transferred += owned;
            }
        }
        let account = &pair["resource_accounts"][&key];
        let saved = |j: usize| account[j].as_i64().unwrap_or_default() as i32;
        let home = w
            .state()
            .players()
            .get(A)
            .unwrap()
            .allocation_resources
            .iter()
            .find(|b| b.kind == d.kind);
        assert_eq!(home.map_or(0, |b| b.imported), transferred, "{key}");
        assert_eq!(home.map_or(0, |b| b.owned), saved(0) + saved(2), "{key}");
        if d.class == Bonus {
            assert_eq!(transferred, saved(1), "{key}");
            imported += transferred;
        } else {
            if saved(2) > 0 {
                terms.give.resources.push((d.kind, saved(2) as u16));
            }
            let other = saved(1) - transferred;
            assert!(other >= 0);
            if other > 0 {
                terms.request.resources.push((d.kind, other as u16));
            }
        }
    }
    assert_eq!(imported, 10);
    // Aggregate the remaining external deliveries, without inferring
    // counterparties, dates or individual agreements.
    w.add_deal(Deal {
        from: A,
        to: PlayerId::new(1),
        active: true,
        expires: 222,
        terms,
    });
    economy::reconcile_resource_changes(r, &mut w);
    let p = w.state().players().get(A).unwrap();
    let grants = pair["luxury_grants"].as_array().unwrap();
    assert_eq!(p.luxury_allocations.len(), grants.len());
    for ((_, k), row) in p.luxury_allocations.iter().zip(grants) {
        assert_eq!(name(*k), row[1]);
    }
    assert_eq!(
        grants
            .iter()
            .filter(|row| row[0] == 3096)
            .map(|row| row[1].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["RESOURCE_JADE", "RESOURCE_MERCURY", "RESOURCE_OLIVES"]
    );
}

#[test]
fn bonus_import_reallocates_existing_luxuries_without_granting_an_amenity() {
    use c6_rules::{GovernorKind::Amani, GovernorPromotion::Affluence};
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(40, 6, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        240,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let host = minor(&mut w, CityState::BuenosAires);
    let mut found = |player, plot| {
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            player,
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        )
    };
    let towns = [82, 88, 94, 100, 106].map(|q| found(A, q));
    let post = found(host, 113);
    w.set_resource(PlotId::new(113), i.diamonds);
    let farm = PlotId::new(114);
    w.set_resource(farm, i.wheat);
    w.set_improvement(farm, i.farm);
    w.edit_governors(A, |g, slots| {
        g.earned[Amani as usize] = 1 | Affluence.bit();
        slots[Amani as usize] = post;
        g.sites.push((Amani, post, Amani.turns_to_establish()));
    });
    let check = |s: &GameState, diamonds, wheat| {
        let p = s.players().get(A).unwrap();
        let imports = |k| {
            p.allocation_resources
                .iter()
                .find(|b| b.kind == k)
                .map_or(0, |b| b.imported)
        };
        assert_eq!((imports(i.diamonds), imports(i.wheat)), (diamonds, wheat));
        assert_eq!(p.luxury_allocations.len(), 4);
        towns.map(|id| s.cities().get(id).unwrap().luxury_amenities)
    };
    economy::reconcile_resource_changes(r, &mut w);
    // Initially the Palace puts the capital ahead of the other four towns.
    assert_eq!(check(w.state(), 1, 0), [0, 1, 1, 1, 1]);
    w.add_envoys(A, host, 1);
    economy::reconcile_resource_changes(r, &mut w);
    assert_eq!(check(w.state(), 2, 1), [0, 1, 1, 1, 1]);
    w.edit_city(towns[0], |c| c.population = 7);
    economy::reconcile_resource_changes(r, &mut w);
    assert_eq!(check(w.state(), 2, 1), [0, 1, 1, 1, 1]);
    w.set_improvement_pillaged(farm, true);
    economy::site_supply_changed(r, &mut w, farm);
    assert_eq!(check(w.state(), 2, 0), [1, 1, 1, 1, 0]);
    w.set_improvement_pillaged(farm, false);
    economy::site_supply_changed(r, &mut w, farm);
    assert_eq!(check(w.state(), 2, 1), [1, 1, 1, 1, 0]);
}
