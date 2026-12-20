//! Built-in multi-leg option strategy templates priced with Black-76.

use crate::{Leg, OptionType, Plan, black76};

/// Shared market inputs for building priced strategy templates.
#[derive(Clone, Copy, Debug)]
pub struct Market {
    pub forward: f64,
    /// Time to expiry in years.
    pub t: f64,
    /// Continuously compounded risk-free rate.
    pub r: f64,
    /// Annualized implied volatility.
    pub iv: f64,
    /// Contract multiplier / lot size.
    pub lot: f64,
}

fn leg(m: Market, kind: OptionType, strike: f64, lots: f64) -> Leg {
    let entry_price = black76(kind, m.forward, strike, m.t, m.r, m.iv).price;
    Leg {
        kind,
        strike,
        qty: lots * m.lot,
        entry_price,
        iv: m.iv,
    }
}

pub fn long_straddle(m: Market, strike: f64) -> Plan {
    Plan {
        legs: vec![
            leg(m, OptionType::Call, strike, 1.0),
            leg(m, OptionType::Put, strike, 1.0),
        ],
    }
}

pub fn short_straddle(m: Market, strike: f64) -> Plan {
    Plan {
        legs: vec![
            leg(m, OptionType::Call, strike, -1.0),
            leg(m, OptionType::Put, strike, -1.0),
        ],
    }
}

pub fn long_strangle(m: Market, put_strike: f64, call_strike: f64) -> Plan {
    Plan {
        legs: vec![
            leg(m, OptionType::Put, put_strike, 1.0),
            leg(m, OptionType::Call, call_strike, 1.0),
        ],
    }
}

pub fn short_strangle(m: Market, put_strike: f64, call_strike: f64) -> Plan {
    Plan {
        legs: vec![
            leg(m, OptionType::Put, put_strike, -1.0),
            leg(m, OptionType::Call, call_strike, -1.0),
        ],
    }
}

pub fn bull_call_spread(m: Market, long_strike: f64, short_strike: f64) -> Plan {
    Plan {
        legs: vec![
            leg(m, OptionType::Call, long_strike, 1.0),
            leg(m, OptionType::Call, short_strike, -1.0),
        ],
    }
}

pub fn bear_put_spread(m: Market, long_strike: f64, short_strike: f64) -> Plan {
    Plan {
        legs: vec![
            leg(m, OptionType::Put, long_strike, 1.0),
            leg(m, OptionType::Put, short_strike, -1.0),
        ],
    }
}

pub fn iron_fly(m: Market, center: f64, wing: f64) -> Plan {
    Plan {
        legs: vec![
            leg(m, OptionType::Put, center - wing, 1.0),
            leg(m, OptionType::Put, center, -1.0),
            leg(m, OptionType::Call, center, -1.0),
            leg(m, OptionType::Call, center + wing, 1.0),
        ],
    }
}

pub fn iron_condor(
    m: Market,
    put_wing: f64,
    short_put: f64,
    short_call: f64,
    call_wing: f64,
) -> Plan {
    Plan {
        legs: vec![
            leg(m, OptionType::Put, put_wing, 1.0),
            leg(m, OptionType::Put, short_put, -1.0),
            leg(m, OptionType::Call, short_call, -1.0),
            leg(m, OptionType::Call, call_wing, 1.0),
        ],
    }
}

pub fn long_butterfly_call(m: Market, lower: f64, center: f64, upper: f64) -> Plan {
    Plan {
        legs: vec![
            leg(m, OptionType::Call, lower, 1.0),
            leg(m, OptionType::Call, center, -2.0),
            leg(m, OptionType::Call, upper, 1.0),
        ],
    }
}

/// The strategies the payoff view offers, laid out around an at-the-money
/// strike with one `width` (strike distance) between legs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    IronCondor,
    IronFly,
    ShortStraddle,
    LongStraddle,
    ShortStrangle,
    LongStrangle,
    BullCallSpread,
    BearPutSpread,
    LongButterfly,
}

impl Strategy {
    pub const ALL: [Strategy; 9] = [
        Strategy::IronCondor,
        Strategy::IronFly,
        Strategy::ShortStraddle,
        Strategy::LongStraddle,
        Strategy::ShortStrangle,
        Strategy::LongStrangle,
        Strategy::BullCallSpread,
        Strategy::BearPutSpread,
        Strategy::LongButterfly,
    ];

    pub fn build(self, m: Market, atm: f64, w: f64) -> Plan {
        match self {
            Strategy::IronCondor => iron_condor(m, atm - 2.0 * w, atm - w, atm + w, atm + 2.0 * w),
            Strategy::IronFly => iron_fly(m, atm, w),
            Strategy::ShortStraddle => short_straddle(m, atm),
            Strategy::LongStraddle => long_straddle(m, atm),
            Strategy::ShortStrangle => short_strangle(m, atm - w, atm + w),
            Strategy::LongStrangle => long_strangle(m, atm - w, atm + w),
            Strategy::BullCallSpread => bull_call_spread(m, atm, atm + w),
            Strategy::BearPutSpread => bear_put_spread(m, atm, atm - w),
            Strategy::LongButterfly => long_butterfly_call(m, atm - w, atm, atm + w),
        }
    }
}

/// Summary statistics for a plan sampled across `[lo, hi]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PayoffStats {
    pub max_profit: f64,
    pub max_loss: f64,
    pub net_entry_cashflow: f64,
}

impl Plan {
    /// Sample expiry P&L over `[lo, hi]` and report net entry cashflow (negative = debit, positive = credit).
    /// Bounded by the range: for exact figures, with unlimited sides, use [`Plan::expiry`].
    pub fn stats(&self, lo: f64, hi: f64, steps: usize) -> PayoffStats {
        let net_entry_cashflow = self.legs.iter().map(|l| -l.qty * l.entry_price).sum();
        let n = steps.max(2);
        let mut max_profit = f64::NEG_INFINITY;
        let mut max_loss = f64::INFINITY;
        for i in 0..=n {
            let x = lo + (hi - lo) * (i as f64 / n as f64);
            let y = self.payoff_at_expiry(x);
            if y > max_profit {
                max_profit = y;
            }
            if y < max_loss {
                max_loss = y;
            }
        }
        PayoffStats {
            max_profit,
            max_loss,
            net_entry_cashflow,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn market() -> Market {
        Market {
            forward: 24_000.0,
            t: 30.0 / 365.0,
            r: 0.065,
            iv: 0.15,
            lot: 25.0,
        }
    }

    #[test]
    fn templates_have_expected_structure_and_bounds() {
        let m = market();
        let ic = iron_condor(m, 23_000.0, 23_500.0, 24_500.0, 25_000.0);
        assert_eq!(ic.legs.len(), 4);
        let s = ic.stats(21_000.0, 27_000.0, 600);
        assert!(s.net_entry_cashflow > 0.0, "iron condor should be a credit");
        assert!(s.max_profit > 0.0 && s.max_loss < 0.0);
        // Defined risk: max profit + |max loss| == wing width * lot.
        assert!((s.max_profit - s.max_loss - 500.0 * m.lot).abs() < 1e-4);

        let fly = iron_fly(m, 24_000.0, 500.0);
        assert_eq!(fly.legs.len(), 4);
        let sf = fly.stats(22_000.0, 26_000.0, 400);
        assert!((sf.max_profit - sf.max_loss - 500.0 * m.lot).abs() < 1e-4);

        let spread = bull_call_spread(m, 24_000.0, 24_500.0);
        let sp = spread.stats(22_000.0, 26_000.0, 400);
        assert!(
            sp.net_entry_cashflow < 0.0,
            "bull call spread should be a debit"
        );
        assert!((sp.max_profit - sp.max_loss - 500.0 * m.lot).abs() < 1e-4);

        let bfly = long_butterfly_call(m, 23_500.0, 24_000.0, 24_500.0);
        assert_eq!(bfly.legs.len(), 3);
        let sb = bfly.stats(22_000.0, 26_000.0, 400);
        assert!(sb.max_profit > 0.0 && sb.max_loss < 0.0);

        let straddle = short_straddle(m, 24_000.0);
        assert!(straddle.value_black76(m.forward, m.t, m.r, 0.0).delta.abs() < 2.0);
    }
}
