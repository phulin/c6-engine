use super::*;
use c6_rules::{WorkKind, works::Object};

impl Effects<'_> {
    // International and domestic adjustment analyzers both value the
    // full outgoing capacity, even before a trader has been recruited.
    pub(super) fn route_stream(&self, y: Yields, count: i32, horizon: i32) -> i32 {
        self.city_yields(
            Yields {
                food: y.food * count,
                production: y.production * count,
                gold: y.gold * count,
                science: y.science * count,
                culture: y.culture * count,
                faith: y.faith * count,
            },
            None,
            horizon,
        )
    }

    pub(super) fn connected_tourism(&self, pct: i32) -> i32 {
        // This effect uses DiscountFixedAmount at turn zero and multiplies
        // by a separate FixedPoint(0.01), truncated to two Q8 ticks.
        self.view
            .trade_tourism_q8()
            .into_iter()
            .map(|n| whole(((n * i64::from(pct) * 2) >> 8) as i32))
            .sum()
    }

    pub(super) fn tourism(&self, pct: i32, horizon: i32) -> i32 {
        if self.view.player().kind == c6_sim::state::PlayerKind::CityState {
            return 0;
        }
        let total: i32 = self
            .view
            .player()
            .cities
            .iter()
            .filter_map(|&id| self.view.city_tourism(id))
            .sum();
        whole(self.stream(total * (pct * ONE / 100), horizon))
    }

    pub(super) fn work_tourism(&self, channel: Channel, pct: i32, horizon: i32) -> i32 {
        if self.view.player().kind == c6_sim::state::PlayerKind::CityState {
            return 0;
        }
        self.cities
            .iter()
            .take(51)
            .map(|o| {
                // The five Heritage rows value each art category and artifacts
                // separately. Each divides total tourism by the matching count.
                let mut counts = [0_i32; 6];
                for work in &o.city.works {
                    match work.kind {
                        WorkKind::Art if channel == Channel::ArtTourismPercent => {
                            if let Some(Object::Art(style)) =
                                work.authorship.and_then(|a| a.id.object())
                            {
                                counts[style as usize] += 1;
                            }
                        }
                        WorkKind::Artifact if channel == Channel::ArtifactTourismPercent => {
                            counts[4] += 1
                        }
                        WorkKind::Music if channel == Channel::MusicTourismPercent => {
                            counts[5] += 1
                        }
                        _ => {}
                    }
                }
                if counts == [0; 6] {
                    return 0;
                }
                let total = self.view.work_tourism(o.city.id).unwrap_or_default();
                counts
                    .into_iter()
                    .filter(|n| *n != 0)
                    .map(|n| whole(self.stream((total / n) * (pct * ONE / 100), horizon)))
                    .sum::<i32>()
            })
            .sum()
    }
}
