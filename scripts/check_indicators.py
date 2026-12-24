"""Compare SpeedyCharts' indicators and candlestick patterns with other implementations.

    cargo run -q -p speedycharts-ta --example dump > dump.json
    python scripts/check_indicators.py dump.json

Needs numpy and pandas: indicators are worked out again here from their published
definitions. With TA-Lib's Python package installed, everything TA-Lib has is compared with
TA-Lib itself too. Averages that remember everything (EMA, Wilder) start differently from
one library to the next and then converge, so values are compared over the last 500 of the
1,500 bars.

Rare patterns need more bars (this one needs TA-Lib):

    cargo run -q --release -p speedycharts-ta --example dump rough > rough.json
    python scripts/check_indicators.py rough.json
"""
import json
import sys

import numpy as np
import pandas as pd

LAST = 500


def main(path):
    d = json.load(open(path))
    b = {k: pd.Series(d[k], dtype=float) for k in ("open", "high", "low", "close", "volume")}
    ours = {k: [pd.Series(c, dtype=float) for c in v] for k, v in d["indicators"].items()}
    bad = []

    def same(name, mine, other):
        a, c = mine.to_numpy()[-LAST:], np.asarray(other, dtype=float)[-LAST:]
        both = np.isfinite(a) & np.isfinite(c)
        scale = max(np.nanmax(np.abs(c), initial=0), 1e-12)
        gap = np.max(np.abs(a - c)[both], initial=0) / scale
        ok = bool(gap < 1e-6 and (np.isfinite(a) == np.isfinite(c)).all())  # numpy's own bools don't add up
        if not ok:
            bad.append(f"{name}: differs by {gap:.2e} of its size, {int((~both).sum())} of {LAST} bars without both")
        return ok

    if not ours:
        import talib

        sys.exit(0 if patterns_agree(talib, b, d) else 1)
    known = with_pandas(b)
    fine = sum(all([same(f"{k}[{i}]", ours[k][i], v) for i, v in enumerate(vs) if v is not None]) for k, vs in known.items())
    print(f"pandas: {fine} of {len(known)} indicators agree")
    left = sorted(set(ours) - set(known))
    print(f"not worked out again here: {', '.join(left)}")
    try:
        import talib
    except ImportError:
        print("TA-Lib: not installed, not compared")
    else:
        with_talib(talib, b, d, ours, same, bad)
    for line in bad:
        print("  " + line)
    sys.exit(1 if bad else 0)


def with_pandas(b):
    o, h, l, c, v = (b[k] for k in ("open", "high", "low", "close", "volume"))
    ema = lambda s, n: s.ewm(span=n, adjust=False, ignore_na=True).mean()
    rma = lambda s, n: s.ewm(alpha=1 / n, adjust=False, ignore_na=True).mean()
    sma = lambda s, n: s.rolling(n).mean()
    total = lambda s, n: s.rolling(n).sum()
    top = lambda s, n: s.rolling(n).max()
    low = lambda s, n: s.rolling(n).min()
    sd = lambda s, n: s.rolling(n).std(ddof=0)
    roc = lambda s, n: 100 * (s / s.shift(n) - 1)
    pick = lambda cond, a, z: pd.Series(np.where(cond, a, z), index=c.index)

    def weighted(s, w):
        w = np.asarray(w, dtype=float)
        return s.rolling(len(w)).apply(lambda x: np.dot(x, w) / w.sum(), raw=True)

    wma = lambda s, n: weighted(s, range(1, n + 1))

    def fit(s, n, at):
        """Least squares over n bars, read off by `at(slope, intercept)`."""
        x = np.arange(n)
        return s.rolling(n).apply(lambda y: at(*np.polyfit(x, y, 1)), raw=True)

    line = lambda s, n: fit(s, n, lambda m, k: m * (n - 1) + k)

    def rsi(s, n):
        m = s.diff()
        return 100 * rma(m.clip(lower=0), n) / rma(m.abs(), n)

    def follow(first, step, warm=0):
        """A series each of whose values is made from the one before it."""
        out = np.full(len(c), np.nan)
        out[warm] = first
        for i in range(warm + 1, len(c)):
            out[i] = step(i, out[i - 1])
        return pd.Series(out)

    tr = pd.concat([h - l, (h - c.shift()).abs(), (l - c.shift()).abs()], axis=1).max(axis=1)
    tr[0] = np.nan
    atr = lambda n: rma(tr, n)
    hl2, hlc3, ohlc4 = (h + l) / 2, (h + l + c) / 3, (o + h + l + c) / 4
    mfm = pick(h > l, (2 * c - l - h) / (h - l), 0)
    ad = (mfm * v).cumsum()
    ch = c.diff()
    r = {}

    # Moving averages
    e1 = ema(c, 20); e2 = ema(e1, 20); e3 = ema(e2, 20)
    r["dema"] = [2 * e1 - e2]
    r["tema"] = [3 * e1 - 3 * e2 + e3]
    e = [c]
    for _ in range(6):
        e.append(ema(e[-1], 5))
    a = 0.7
    r["t3"] = [-(a**3) * e[6] + (3 * a**2 + 3 * a**3) * e[5] + (-6 * a**2 - 3 * a - 3 * a**3) * e[4] + (1 + 3 * a + a**3 + 3 * a**2) * e[3]]
    r["trima"] = [weighted(c, list(range(1, 11)) + list(range(10, 0, -1)))]
    r["hma"] = [wma(2 * wma(c, 10) - wma(c, 20), 4)]
    er = (c.diff(10).abs() / total(ch.abs(), 10)).to_numpy()
    k = (er * (2 / 3 - 2 / 31) + 2 / 31) ** 2
    r["kama"] = [follow(c[9], lambda i, p: p + k[i] * (c[i] - p), 9)]
    r["smma"] = [rma(c, 14)]
    r["vwma"] = [total(c * v, 20) / total(v, 20)]
    r["alma"] = [weighted(c, np.exp(-((np.arange(9) - 0.85 * 8) ** 2) / (2 * (9 / 6) ** 2)))]
    r["zlema"] = [ema((2 * c - c.shift(9)).dropna(), 20).reindex(c.index)]
    r["linearreg"] = [line(c, 14)]
    r["tsf"] = [fit(c, 14, lambda m, k: m * 14 + k)]
    r["mcginley"] = [follow(c[0], lambda i, p: p + (c[i] - p) / (14 * (c[i] / p) ** 4))]
    cm = (100 * c.diff(9) / total(ch.abs(), 9)).abs().to_numpy()
    r["vidya"] = [follow(c[9], lambda i, p: p + cm[i] / 100 * 2 / 15 * (c[i] - p), 9)]
    n1 = (top(h, 8) - low(l, 8)) / 8
    dim = (np.log(n1 + n1.shift(8)) - np.log((top(h, 16) - low(l, 16)) / 16)) / np.log(2)
    al = np.exp(-4.6 * (dim - 1)).clip(0.01, 1).to_numpy()
    r["frama"] = [follow(c[15], lambda i, p: p + al[i] * (c[i] - p), 15)]
    r["median_ma"] = [c.rolling(9).median()]
    r["ma_ribbon"] = [ema(c, n) for n in range(10, 70, 10)]
    r["gmma"] = [ema(c, n) for n in (3, 5, 8, 10, 12, 15, 30, 35, 40, 45, 50, 60)]

    # Trend
    conv, base = (top(h, 9) + low(l, 9)) / 2, (top(h, 26) + low(l, 26)) / 2
    r["ichimoku"] = [conv, base, ((conv + base) / 2).shift(25), ((top(h, 52) + low(l, 52)) / 2).shift(25)]
    jaw, teeth, lips = rma(hl2, 13).shift(8), rma(hl2, 8).shift(5), rma(hl2, 5).shift(3)
    r["alligator"] = [jaw, teeth, lips]
    r["gator"] = [(jaw - teeth).abs(), -(teeth - lips).abs()]
    r["fractals"] = [h.shift(2).where(h.shift(2) == top(h, 5)).ffill(), l.shift(2).where(l.shift(2) == low(l, 5)).ffill()]
    r["chandelier"] = [top(h, 22) - 3 * atr(22), low(l, 22) + 3 * atr(22)]
    r["chande_kroll"] = [low(low(l, 10) + atr(10), 9), top(top(h, 10) - atr(10), 9)]
    since = lambda s, n, f: s.rolling(n + 1).apply(lambda x: f(x[::-1]), raw=True)
    up, dn = 100 * (14 - since(h, 14, np.argmax)) / 14, 100 * (14 - since(l, 14, np.argmin)) / 14
    r["aroon"] = [up, dn]
    r["aroonosc"] = [up - dn]
    u, w = h.diff(), -l.diff()
    pdm, mdm = pick((u > w) & (u > 0), u, 0), pick((w > u) & (w > 0), w, 0)
    pdm[0] = mdm[0] = np.nan
    pdi, mdi = 100 * rma(pdm, 14) / atr(14), 100 * rma(mdm, 14) / atr(14)
    dx = 100 * (pdi - mdi).abs() / (pdi + mdi)
    adx = rma(dx, 14)
    r["dx"] = [dx]
    r["adxr"] = [(adx + adx.shift(13)) / 2]
    r["plus_dm"], r["minus_dm"] = [14 * rma(pdm, 14)], [14 * rma(mdm, 14)]
    r["vortex"] = [total((h - l.shift()).abs(), 14) / total(tr, 14), total((l - h.shift()).abs(), 14) / total(tr, 14)]
    rng = ema(h - l, 9)
    r["mass"] = [total(rng / ema(rng, 9), 25)]
    r["chop"] = [100 * np.log10(total(tr, 14) / (top(h, 14) - low(l, 14))) / np.log10(14)]
    r["efficiency"] = [c.diff(10).abs() / total(ch.abs(), 10)]
    r["dpo"] = [c.shift(11) - sma(c, 21)]

    # Bands
    r["envelope"] = [sma(c, 20), sma(c, 20) * 1.025, sma(c, 20) * 0.975]
    wd = 4 * (h - l) / (h + l)
    r["accbands"] = [sma(h * (1 + wd), 20), sma(c, 20), sma(l * (1 - wd), 20)]
    r["starc"] = [sma(c, 6), sma(c, 6) + 2 * atr(15), sma(c, 6) - 2 * atr(15)]
    r["atr_bands"] = [c + 2 * atr(14), c - 2 * atr(14)]
    x = np.arange(100)

    def spread(y):
        m, k = np.polyfit(x, y, 1)
        return np.sqrt(np.mean((y - m * x - k) ** 2))

    mid, dev = line(c, 100), c.rolling(100).apply(spread, raw=True)
    r["linreg_channel"] = [mid, mid + 2 * dev, mid - 2 * dev]
    r["midpoint"], r["midprice"] = [(top(c, 14) + low(c, 14)) / 2], [(top(h, 14) + low(l, 14)) / 2]
    r["percent_b"] = [(c - sma(c, 20) + 2 * sd(c, 20)) / (4 * sd(c, 20))]
    r["bbw"] = [400 * sd(c, 20) / sma(c, 20)]

    # Momentum
    r["mom"], r["roc"], r["rocp"], r["rocr"], r["rocr100"] = [c.diff(10)], [roc(c, 10)], [roc(c, 10) / 100], [c / c.shift(10)], [100 * c / c.shift(10)]
    r["cci"] = [(hlc3 - sma(hlc3, 20)) / (0.015 * hlc3.rolling(20).apply(lambda x: np.abs(x - x.mean()).mean(), raw=True))]
    r["cmo"] = [2 * rsi(c, 14) - 100]
    r["chandemo"] = [100 * c.diff(9) / total(ch.abs(), 9)]
    r["willr"] = [-100 * (top(h, 14) - c) / (top(h, 14) - low(l, 14))]
    r["bop"] = [(c - o) / (h - l)]
    r["apo"] = [ema(c, 12) - ema(c, 26)]
    p = 100 * (ema(c, 12) / ema(c, 26) - 1)
    r["ppo"] = [p - ema(p, 9), p, ema(p, 9)]
    f, m = hlc3 * v, hlc3.diff()
    r["mfi"] = [100 * total(f.where(m > 0, 0), 14) / total(f.where(m != 0, 0), 14)]
    kf = 100 * (c - low(l, 5)) / (top(h, 5) - low(l, 5))
    r["stochf"] = [kf, sma(kf, 3)]
    rs = rsi(c, 14)
    ks = sma(100 * (rs - low(rs, 14)) / (top(rs, 14) - low(rs, 14)), 3)
    r["stochrsi"] = [ks, sma(ks, 3)]
    hh, ll = top(h, 10), low(l, 10)
    s = 200 * ema(ema(c - (hh + ll) / 2, 3), 3) / ema(ema(hh - ll, 3), 3)
    r["smi"] = [s, ema(s, 10)]
    t = roc(ema(ema(ema(c, 18), 18), 18), 1)
    r["trix"] = [t, ema(t, 9)]
    t = 100 * ema(ema(ch, 25), 13) / ema(ema(ch.abs(), 25), 13)
    r["tsi"] = [t, ema(t, 13)]
    bp = c - np.minimum(l, c.shift())
    avg = lambda n: total(bp, n) / total(tr, n)
    r["ultosc"] = [100 * (4 * avg(7) + 2 * avg(14) + avg(28)) / 7]
    r["imi"] = [100 * total((c - o).clip(lower=0), 14) / total((c - o).abs(), 14)]
    ao = sma(hl2, 5) - sma(hl2, 34)
    r["ao"], r["ac"] = [ao], [ao - sma(ao, 5)]
    r["bull_bear"] = [h - ema(c, 13), l - ema(c, 13)]
    sw = lambda s: (s + 2 * s.shift() + 2 * s.shift(2) + s.shift(3)) / 6
    g = sma(sw(c - o), 10) / sma(sw(h - l), 10)
    r["rvgi"] = [g, sw(g)]
    kst = sma(roc(c, 10), 10) + 2 * sma(roc(c, 15), 10) + 3 * sma(roc(c, 20), 10) + 4 * sma(roc(c, 30), 15)
    r["kst"] = [kst, sma(kst, 9)]
    r["coppock"] = [wma(roc(c, 14) + roc(c, 11), 10)]
    sg = np.sign(ch.fillna(0)).to_numpy()
    streak = follow(0, lambda i, p: 0 if sg[i] == 0 else (p + sg[i] if p * sg[i] > 0 else sg[i]))
    rank = lambda s, n: s.rolling(n + 1).apply(lambda x: 100 * np.sum(x[:-1] < x[-1]) / n, raw=True)
    r["connors_rsi"] = [(rsi(c, 3) + rsi(streak, 2) + rank(roc(c, 1), 100)) / 3]
    q = ((hl2 - low(hl2, 9)) / (top(hl2, 9) - low(hl2, 9)) - 0.5).to_numpy()
    xs = follow(0.66 * q[8], lambda i, p: np.clip(0.66 * q[i] + 0.67 * p, -0.999, 0.999), 8).to_numpy()
    fi = follow(0, lambda i, p: 0.5 * np.log((1 + xs[i]) / (1 - xs[i])) + 0.5 * p, 8)
    r["fisher"] = [fi, fi.shift()]
    e = ema(hlc3, 10)
    t = ema((hlc3 - e) / (0.015 * ema((hlc3 - e).abs(), 10)), 21)
    r["wavetrend"] = [t, sma(t, 4)]
    m = ema(c, 23) - ema(c, 50)
    st = lambda s: (100 * (s - low(s, 10)) / (top(s, 10) - low(s, 10))).where(top(s, 10) > low(s, 10), 50)
    half = lambda s: s.dropna().ewm(alpha=0.5, adjust=False).mean().reindex(c.index)
    r["stc"] = [half(st(half(st(m))))]
    mid = ((top(h, 20) + low(l, 20)) / 2 + sma(c, 20)) / 2
    r["squeeze"] = [line(c - mid, 20), pick(2 * sd(c, 20) < 1.5 * sma(tr, 20), 0, np.nan)]
    r["disparity"] = [100 * (c / ema(c, 14) - 1)]
    r["psy"] = [100 * sma((ch > 0).astype(float), 12)]
    r["qstick"] = [sma(c - o, 14)]

    # Volume
    r["ad"], r["adosc"] = [ad], [ema(ad, 3) - ema(ad, 10)]
    r["cmf"] = [total(mfm * v, 20) / total(v, 20)]
    r["force"] = [ema(ch * v, 13)]
    r["eom"] = [sma(10000 * hl2.diff() * (h - l) / v, 14)]
    f = pick(hlc3.diff() >= 0, v, -v)
    f[0] = np.nan
    kl = ema(f, 34) - ema(f, 55)
    r["klinger"] = [kl, ema(kl, 13)]
    ret = c / c.shift()
    r["nvi"] = [1000 * ret.where(v < v.shift(), 1).cumprod(), None]
    r["pvi"] = [1000 * ret.where(v > v.shift(), 1).cumprod(), None]
    r["pvt"] = [(c.pct_change() * v).cumsum()]
    r["volume_osc"] = [100 * (ema(v, 5) / ema(v, 10) - 1)]
    r["vroc"], r["rvol"], r["turnover"] = [roc(v, 14)], [v / sma(v, 20)], [hlc3 * v, sma(hlc3 * v, 20)]

    # Volatility
    r["natr"], r["trange"], r["adr"] = [100 * atr(14) / c], [tr], [sma(h - l, 14)]
    r["stddev"] = [sd(c, 20)]
    lr = np.log(c).diff()
    r["hv"] = [100 * lr.rolling(20).std() * np.sqrt(252)]
    r["parkinson"] = [100 * np.sqrt(252 * sma(np.log(h / l) ** 2, 20) / (4 * np.log(2)))]
    r["garman_klass"] = [100 * np.sqrt(252 * sma(0.5 * np.log(h / l) ** 2 - (2 * np.log(2) - 1) * np.log(c / o) ** 2, 20))]
    s10 = sd(c, 10)
    ups, dns = ema(s10.where(ch > 0, 0).where(s10.notna()), 14), ema(s10.where(ch <= 0, 0).where(s10.notna()), 14)
    r["rvi"] = [100 * ups / (ups + dns)]
    r["ulcer"] = [np.sqrt(sma((100 * (c / top(c, 14) - 1)) ** 2, 14))]
    r["chaikin_vol"] = [roc(ema(h - l, 10), 10)]

    # Statistics
    r["zscore"], r["var"] = [(c - sma(c, 20)) / sd(c, 20)], [c.rolling(20).var(ddof=0)]
    r["avgdev"] = [c.rolling(14).apply(lambda x: np.abs(x - x.mean()).mean(), raw=True)]
    r["linearreg_slope"] = [fit(c, 14, lambda m, k: m)]
    r["linearreg_angle"] = [fit(c, 14, lambda m, k: np.degrees(np.arctan(m)))]
    r["linearreg_intercept"] = [fit(c, 14, lambda m, k: k)]
    r["r_squared"] = [c.rolling(14).apply(lambda y: np.corrcoef(np.arange(14), y)[0, 1] ** 2, raw=True)]
    r["percent_rank"] = [rank(c, 100)]
    r["log_return"] = [100 * lr]
    r["drawdown"] = [100 * (c / h.cummax() - 1)]
    pc = c.pct_change()
    r["sharpe"] = [pc.rolling(63).mean() / pc.rolling(63).std() * np.sqrt(252)]
    r["autocorrelation"] = [lr.rolling(50).corr(lr.shift())]
    r["avgprice"], r["medprice"], r["typprice"], r["wclprice"] = [ohlc4], [hl2], [hlc3], [(h + l + 2 * c) / 4]
    return r


def with_talib(ta, b, d, ours, same, bad):
    o, h, l, c, v = (b[k].to_numpy() for k in ("open", "high", "low", "close", "volume"))
    psar = lambda: pd.Series(ours["sar"][0]).fillna(ours["sar"][1])
    calls = {
        "dema": ta.DEMA(c, 20), "tema": ta.TEMA(c, 20), "t3": ta.T3(c, 5, 0.7), "trima": ta.TRIMA(c, 20), "kama": ta.KAMA(c, 10),
        "mama": ta.MAMA(c, 0.5, 0.05), "linearreg": ta.LINEARREG(c, 14), "tsf": ta.TSF(c, 14), "aroon": ta.AROON(h, l, 14)[::-1],
        "aroonosc": ta.AROONOSC(h, l, 14), "dx": ta.DX(h, l, c, 14), "adxr": ta.ADXR(h, l, c, 14), "plus_dm": ta.PLUS_DM(h, l, 14),
        "minus_dm": ta.MINUS_DM(h, l, 14), "midpoint": ta.MIDPOINT(c, 14), "midprice": ta.MIDPRICE(h, l, 14), "mom": ta.MOM(c, 10),
        "roc": ta.ROC(c, 10), "rocp": ta.ROCP(c, 10), "rocr": ta.ROCR(c, 10), "rocr100": ta.ROCR100(c, 10), "cci": ta.CCI(h, l, c, 20),
        "cmo": ta.CMO(c, 14), "willr": ta.WILLR(h, l, c, 14), "bop": ta.BOP(o, h, l, c), "apo": ta.APO(c, 12, 26, 1),
        "mfi": ta.MFI(h, l, c, v, 14), "stochf": ta.STOCHF(h, l, c, 5, 3, 0), "ultosc": ta.ULTOSC(h, l, c, 7, 14, 28),
        "ad": ta.AD(h, l, c, v), "adosc": ta.ADOSC(h, l, c, v, 3, 10), "natr": ta.NATR(h, l, c, 14), "trange": ta.TRANGE(h, l, c),
        "stddev": ta.STDDEV(c, 20, 1), "var": ta.VAR(c, 20, 1), "linearreg_slope": ta.LINEARREG_SLOPE(c, 14),
        "linearreg_angle": ta.LINEARREG_ANGLE(c, 14), "linearreg_intercept": ta.LINEARREG_INTERCEPT(c, 14),
        "ht_trendline": ta.HT_TRENDLINE(c), "ht_dcperiod": ta.HT_DCPERIOD(c), "ht_dcphase": ta.HT_DCPHASE(c), "ht_phasor": ta.HT_PHASOR(c),
        "ht_sine": ta.HT_SINE(c), "ht_trendmode": ta.HT_TRENDMODE(c), "avgprice": ta.AVGPRICE(o, h, l, c), "medprice": ta.MEDPRICE(h, l),
        "typprice": ta.TYPPRICE(h, l, c), "wclprice": ta.WCLPRICE(h, l, c),
    }
    fine = 0
    for name, want in calls.items():
        want = want if isinstance(want, (tuple, list)) else [want]
        fine += all([same(f"TA-Lib {name}[{i}]", ours[name][i], w) for i, w in enumerate(want)])
    fine += same("TA-Lib ppo", ours["ppo"][1], ta.PPO(c, 12, 26, 1)) + same("TA-Lib trix", ours["trix"][0], ta.TRIX(c, 18)) + same("TA-Lib sar", psar(), ta.SAR(h, l, 0.02, 0.2))
    print(f"TA-Lib: {fine} of {len(calls) + 3} indicators agree")
    if not patterns_agree(ta, b, d):
        bad.append("candlestick patterns: see above")


def patterns_agree(ta, b, d):
    o, h, l, c = (b[k].to_numpy() for k in ("open", "high", "low", "close"))
    good, never = 0, []
    for name, col in d["patterns"].items():
        mine = np.nan_to_num(np.array(col, dtype=float))
        theirs = getattr(ta, name.upper())(o, h, l, c)
        # TA-Lib starts a little earlier or later by pattern; ours are ready by bar 30.
        off = 30 + np.flatnonzero(mine[30:] != theirs[30:])
        good += len(off) == 0
        if not theirs[30:].any():
            never.append(name)
        if len(off):
            print(f"  {name}: {len(off)} bars differ, TA-Lib finds {int((theirs != 0).sum())}; first at {off[0]}: {mine[off[0]]:.0f}, TA-Lib {theirs[off[0]]}")
    print(f"TA-Lib: {good} of {len(d['patterns'])} candlestick patterns agree on every one of {len(c):,} bars")
    print(f"never found in these bars: {', '.join(never) or 'none'}")
    return good == len(d["patterns"])


if __name__ == "__main__":
    main(sys.argv[1])
