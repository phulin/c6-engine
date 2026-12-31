//! City and empire attributes use the same 256 ticks per point.
use c6_core::Q8;
use c6_core::Yields;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IncomeQ8 {
    pub gold: i64,
    pub faith: i64,
    pub science: i64,
    pub culture: i64,
}

pub(super) fn ticks(n: i32) -> i64 {
    Q8::from_hundredths(i64::from(n)).0
}

/// GameAttribute adds the signed percentage change to the original
/// amount. Truncating the combined value loses a tick under penalties.
pub(super) fn rate(base: i64, pct: i32) -> i64 {
    base + base * i64::from(pct.max(-100)) / 100
}
impl IncomeQ8 {
    pub(crate) fn flat(y: Yields) -> Self {
        Self {
            gold: ticks(y.gold),
            science: ticks(y.science),
            culture: ticks(y.culture),
            faith: ticks(y.faith),
        }
    }
    pub(crate) fn modify(&mut self, pct: Yields, common: i32, faith_conversion: bool) {
        // Menelik converts calculated Faith into the destination base.
        self.faith = rate(self.faith, pct.faith + common);
        if faith_conversion && self.faith > 0 {
            let offset = self.faith * 15 / 100;
            self.science += offset;
            self.culture += offset;
        }
        self.gold = rate(self.gold, pct.gold + common);
        self.science = rate(self.science, pct.science + common);
        self.culture = rate(self.culture, pct.culture + common);
    }
    pub(super) fn hundredths(self, other: Yields) -> Yields {
        Yields {
            gold: (Q8(self.gold).trunc_hundredths()) as i32,
            faith: (Q8(self.faith).trunc_hundredths()) as i32,
            ..self.research_with(other)
        }
    }
    fn research_with(self, other: Yields) -> Yields {
        Yields {
            science: (Q8(self.science).trunc_hundredths()) as i32,
            culture: (Q8(self.culture).trunc_hundredths()) as i32,
            ..other
        }
    }
    pub fn research(self) -> Yields {
        self.research_with(Yields::ZERO)
    }
}
impl std::ops::AddAssign for IncomeQ8 {
    fn add_assign(&mut self, rhs: Self) {
        self.gold += rhs.gold;
        self.faith += rhs.faith;
        self.science += rhs.science;
        self.culture += rhs.culture;
    }
}

/// ComputeTurnsLeft uses the exact balance, with a minimum of one turn
/// even when the bank already covers the price. Costs use hundredths,
/// accumulated progress and overflow use 1/6400 units.
pub fn research_turns(cost: i32, accumulated: i64, rate_q8: i64) -> i32 {
    if rate_q8 <= 0 {
        return -1;
    }
    let due = (i64::from(cost) * crate::state::income::CENT - accumulated).max(0);
    let rate = rate_q8 * crate::state::income::TICK;
    ((due + rate - 1) / rate).max(1) as i32
}
