//! XP2 calendars use signed month counts and one-based game turns.
//! Standard always begins at 4000 BC. Other modes use StartEras.Year.
use crate::{Era, GameSpeed};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Calendar {
    #[default]
    Standard,
    StandardFromStartEra(Era),
    Years(Era),
    BiYearly(Era),
    Seasons(Era),
    Months(Era),
}

impl Calendar {
    pub const fn start_year(self) -> i32 {
        let era = match self {
            Self::Standard => return -4000,
            Self::StandardFromStartEra(e)
            | Self::Years(e)
            | Self::BiYearly(e)
            | Self::Seasons(e)
            | Self::Months(e) => e,
        };
        match era {
            // The stock StartEras table has no Future entry.
            Era::Ancient | Era::Future => -4000,
            Era::Classical => -1000,
            Era::Medieval => 500,
            Era::Renaissance => 1350,
            Era::Industrial => 1725,
            Era::Modern => 1890,
            Era::Atomic => 1945,
            Era::Information => 1995,
        }
    }

    pub fn turn_month(self, speed: GameSpeed, turn: u32) -> i32 {
        let elapsed = turn.saturating_sub(1);
        let n = elapsed.min(i32::MAX as u32) as i32;
        let months = match self {
            Self::Standard | Self::StandardFromStartEra(_) => speed.elapsed_months(elapsed),
            Self::Years(_) => n.saturating_mul(12),
            Self::BiYearly(_) => n.saturating_mul(24),
            Self::Seasons(_) => n.saturating_mul(3),
            Self::Months(_) => n,
        };
        months.saturating_add(self.start_year() * 12)
    }

    pub fn turn_year(self, speed: GameSpeed, turn: u32) -> i32 {
        // Native signed division truncates a partial year toward zero.
        self.turn_month(speed, turn) / 12
    }

    /// Native start-turn lookup. Standard and Months ignore the month.
    /// Seasons multiplies elapsed years by the month divided by four.
    pub fn turn_from_date(self, speed: GameSpeed, year: i32, month: u8) -> u32 {
        let years = year.saturating_sub(self.start_year()).max(0) as u32;
        let month = u32::from(month % 12);
        let elapsed = match self {
            Self::Standard | Self::StandardFromStartEra(_) => {
                let mut remaining = years.saturating_mul(12);
                let mut count = 0;
                let mut stride = 1;
                for &(step, turns) in speed.calendar() {
                    stride = step as u32;
                    let used = turns.min(remaining / stride);
                    remaining -= used * stride;
                    count += used;
                    if used < turns {
                        break;
                    }
                }
                count + remaining / stride
            }
            Self::Years(_) => years,
            Self::BiYearly(_) => years + month / 6,
            Self::Seasons(_) => years * (month / 4),
            Self::Months(_) => years.saturating_mul(12),
        };
        elapsed.saturating_add(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use GameSpeed::*;
    #[test]
    fn calendar_speeds_use_all_segments_and_extend_the_last_rate() {
        for (speed, first, last) in [
            (Online, 960, 12),
            (Quick, 720, 12),
            (Standard, 480, 6),
            (Epic, 300, 6),
            (Marathon, 180, 1),
        ] {
            let c = Calendar::Standard;
            assert_eq!(c.turn_month(speed, 0), -48000);
            assert_eq!(c.turn_year(speed, 1), -4000);
            assert_eq!(c.turn_month(speed, 2), -48000 + first);
            let end = speed.turn_limit() + 1;
            assert_eq!(c.turn_year(speed, end), 2050);
            assert_eq!(c.turn_month(speed, end + 1), 24600 + last);
            assert_eq!(c.turn_from_date(speed, 2050, 11), end);
            assert_eq!(c.turn_from_date(speed, 2051, 0), end + 12 / last as u32);
        }
        let c = Calendar::Standard;
        assert_eq!(c.turn_year(Standard, 76), -1000);
        assert_eq!(c.turn_year(Standard, 77), -975);
        assert_eq!(c.turn_from_date(Standard, -976, 11), 76);
        assert_eq!(c.turn_from_date(Standard, -975, 0), 77);
        assert_eq!(
            Calendar::StandardFromStartEra(Era::Atomic).turn_year(Quick, 1),
            1945
        );
    }

    #[test]
    fn calendar_alternate_modes_preserve_stock_start_lookup_arithmetic() {
        use Era::*;
        let seasons = Calendar::Seasons(Classical);
        assert_eq!(seasons.turn_month(Online, 2), -11997);
        assert_eq!(seasons.turn_year(Epic, 2), -999);
        assert_eq!(seasons.turn_from_date(Quick, -990, 3), 1);
        assert_eq!(seasons.turn_from_date(Quick, -990, 8), 21);
        let bi = Calendar::BiYearly(Industrial);
        assert_eq!(bi.turn_year(Quick, 4), 1731);
        assert_eq!(bi.turn_from_date(Quick, 1731, 18), 8);
        assert_eq!(
            Calendar::Months(Modern).turn_from_date(Standard, 1892, 5),
            25
        );
        assert_eq!(
            Calendar::Months(Modern).turn_month(Standard, 3),
            1890 * 12 + 2
        );
        assert_eq!(Calendar::Years(Medieval).turn_year(Epic, 4), 503);
        assert_eq!(
            Calendar::Years(Information).turn_from_date(Epic, 1994, 4),
            1
        );
        assert_eq!(Calendar::Years(Future).start_year(), -4000);
    }
}
