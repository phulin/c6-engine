//! Live GetTourismAt values. The lens visits a single owned site regardless
//! of working range. Neither the city total nor the ledger is a sum of these.
use super::*;
use crate::state::{City, works::Venue};
use c6_core::PlotId;

pub fn tourism_at(r: &CompiledRules, s: &GameState, plot: PlotId) -> i32 {
    let b = s.board();
    let Some(city) = b.city_owner(plot).and_then(|id| s.cities().get(id)) else {
        return 0;
    };
    let Some(player) = s.players().get(city.owner) else {
        return 0;
    };
    let ctx = Evaluation::for_city(r, s, city.owner, city.id);
    let local = |channel| ctx.sum_i32(TargetKind::City, channel);
    let percent = 100 + bonus(r, s, city.owner, Channel::TourismPercent);
    let scale = |value: i32| value * percent / 100;
    let mut total = if b.has_structure(plot) {
        district_at(r, s, player, city, plot, percent)
    } else if let Some(kind) = b.improvement(plot) {
        scale(improvement_value(r, s, player, ctx, plot, kind, &mut None).unwrap_or(0))
    } else if b.has_feature(plot) {
        // The lens displays the unscaled feature amount only on bare features.
        local(Channel::TourismPerFeature)
    } else {
        0
    };

    if let Some(park) = s.parks().iter().find(|park| park.plots[3] == plot) {
        let appeal: i32 = park
            .plots
            .iter()
            .map(|&p| crate::progression::parks::appeal(r, s, p))
            .sum();
        let value = appeal * (100 + local(Channel::ParkTourismPercent).max(0)) / 100;
        let factor = 100 + bonus(r, s, city.owner, Channel::ParkTourismPercent).max(0);
        total += scale((value * (factor * 256 / 100)) >> 8);
    }
    let power = crate::economy::power::free_power_at_plot(r, s, plot);
    if power > 0 {
        let green = local(Channel::GreenEnergyTourismPercent);
        if green > 0 {
            // XP2 adds the percentage to 100 times the power in this
            // query. City income instead multiplies the two.
            total += scale((power * 100 + green) / 100);
        }
    }
    total
}

fn district_at(
    r: &CompiledRules,
    s: &GameState,
    player: &Player,
    city: &City,
    plot: PlotId,
    percent: i32,
) -> i32 {
    let mut rows = locations::Records {
        percent: Some(percent),
        ..Default::default()
    };
    // The district lens uses the base Holy City amount, without local
    // religious scaling, and includes adjacency as a separate addition.
    let holy = player
        .religion
        .and_then(|id| s.religions().get(id))
        .and_then(|rel| s.cities().get(rel.holy_city))
        .is_some_and(|host| {
            player.city_with_same_local_id(s.players().get(host.owner).unwrap(), host.id)
                == Some(city.id)
        });
    locations::districts(r, s, city, if holy { 8 } else { 0 }, &mut rows);
    if let Some(d) = s
        .board()
        .district(plot)
        .and_then(|id| s.districts().get(id))
    {
        let value = crate::economy::adjacency_tourism(
            r,
            s,
            d,
            Evaluation::for_city(r, s, city.owner, city.id),
        );
        if value > 0 {
            rows.add(plot, value);
        }
    }
    let wonder = s.completed_wonder_at(plot);
    if let Some(k) = wonder {
        rows.add(plot, wonder_tourism(r, s, player, city.id, k));
    }
    let mut works = Vec::new();
    crate::progression::works::split_output(r, s, city, |venue, value| {
        let here = match venue {
            Venue::Building(k) => city.building_plot(k) == Some(plot),
            Venue::Wonder(k) => wonder == Some(k),
        };
        if here && value > 0 {
            works.push((venue, value));
        }
    });
    // A building at this coordinate appears once even if a transferred
    // collection has duplicate rows.
    for (i, &(venue, _)) in works.iter().enumerate() {
        if !works[..i].iter().any(|&(v, _)| v == venue) {
            rows.add(
                plot,
                works[i..]
                    .iter()
                    .filter(|(v, _)| *v == venue)
                    .map(|(_, value)| *value)
                    .sum(),
            );
        }
    }
    rows.entries
        .iter()
        .filter(|(p, _)| *p == plot)
        .map(|(_, v)| *v)
        .sum()
}
