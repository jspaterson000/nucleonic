//! herdr-forecast: where each usage limit will land by its reset.
//!
//! Reads one JSON document on stdin (from `herdr-usage --forecast-input`) and
//! writes forecasts on stdout. Pure maths, no I/O apart from stdin and stdout.
//!
//! Model, per weekly window:
//! 1. Rate: percent per token, from a recency-weighted fit of past readings
//!    against the token logs. It follows changes in model mix and in limits.
//! 2. Demand: future hours replay real past days (day blocks, recent days and
//!    the same weekday or weekend kind weighted up). The rest of today is
//!    scaled by how busy today has been so far.
//! 3. Monte Carlo: 400 paths, each with its own rate drawn from the fit's
//!    uncertainty. The output is the median path, a 10-90% band, the chance of
//!    running out before reset and when that happens.
//!
//! Short windows (5 h) use a blend of the recent and the average pace.
//!
//! `--score` replays the reading history: at each past point it forecasts with
//! only the data known then, and compares with what happened.

use serde_json::{json, Value};
use std::io::Read;

const SIMS: usize = 400;
/// Decay for readings in the rate fit (seconds). HERDR_FORECAST_TAU_H tunes it
/// for `--score` runs.
/// Model constants; HERDR_FORECAST_<NAME> overrides them for `--score` runs.
fn param(name: &str, default: f64) -> f64 {
    std::env::var(format!("HERDR_FORECAST_{name}")).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn rate_tau() -> f64 {
    std::env::var("HERDR_FORECAST_TAU_H").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(72.0) * 3600.0
}
/// Weight per day of age when picking a past day to replay.
const DAY_DECAY: f64 = 0.82;

// ---------------------------------------------------------------- random ---

/// xorshift64*: small, fast and deterministic, so the output is stable.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn normal(&mut self) -> f64 {
        let a = self.unit().max(1e-12);
        let b = self.unit();
        (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }
}

// ---------------------------------------------------------------- inputs ---

/// Hourly token counts. Hour `i` covers [(start_hour + i) * 3600, +3600).
#[derive(Clone)]
struct Series {
    start_hour: i64,
    v: Vec<f64>,
    /// prefix[i] = tokens in hours before index i.
    prefix: Vec<f64>,
    /// Tokens in the hour holding `now` all happened before `now`.
    now: f64,
}

impl Series {
    fn new(start_hour: i64, v: Vec<f64>, now: f64) -> Self {
        let mut prefix = Vec::with_capacity(v.len() + 1);
        prefix.push(0.0);
        for x in &v {
            prefix.push(prefix[prefix.len() - 1] + x);
        }
        Series { start_hour, v, prefix, now }
    }

    fn hour(&self, h: i64) -> f64 {
        let i = h - self.start_hour;
        if i >= 0 && (i as usize) < self.v.len() {
            self.v[i as usize]
        } else {
            0.0
        }
    }

    /// Cumulative tokens from the start of the series to `t`.
    fn cum(&self, t: f64) -> f64 {
        let t = t.min(self.now);
        let h = (t / 3600.0).floor() as i64;
        let i = (h - self.start_hour).clamp(0, self.v.len() as i64) as usize;
        let total = self.prefix[i];
        let base = h as f64 * 3600.0;
        let now_hour = (self.now / 3600.0).floor() as i64;
        let span = if h == now_hour { (self.now - base).max(1.0) } else { 3600.0 };
        total + self.hour(h) * ((t - base) / span).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct Reading {
    t: f64,
    minutes: i64,
    used: f64,
    reset: f64,
}

struct Window {
    minutes: i64,
    used: f64,
    reset: f64,
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

fn parse_series(v: &Value, start_hour: i64, now: f64) -> Series {
    let v = v.as_array().map(|a| a.iter().map(|x| num(x).unwrap_or(0.0).max(0.0)).collect()).unwrap_or_default();
    Series::new(start_hour, v, now)
}

fn parse_readings(v: &Value) -> Vec<Reading> {
    let mut out: Vec<Reading> = v
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    let r = r.as_array()?;
                    Some(Reading {
                        t: num(r.first()?)?,
                        minutes: num(r.get(1)?)? as i64,
                        used: num(r.get(2)?)?,
                        reset: num(r.get(3)?)?,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.t.total_cmp(&b.t));
    out
}

fn parse_windows(v: &Value) -> Vec<Window> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|w| {
                    Some(Window {
                        minutes: w.get("minutes")?.as_i64()?,
                        used: num(w.get("used_percent")?)?,
                        reset: num(w.get("resets_at")?)?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

// -------------------------------------------------------------- calendar ---

struct Clock {
    offset: f64,
}

impl Clock {
    fn day(&self, t: f64) -> i64 {
        ((t + self.offset) / 86_400.0).floor() as i64
    }
    fn hour_of_day(&self, t: f64) -> usize {
        (((t + self.offset) / 3600.0).floor() as i64).rem_euclid(24) as usize
    }
    fn day_start(&self, day: i64) -> f64 {
        day as f64 * 86_400.0 - self.offset
    }
    /// 1970-01-01 was a Thursday; days 2 and 3 (mod 7) are Saturday and Sunday.
    fn weekend(&self, day: i64) -> bool {
        matches!(day.rem_euclid(7), 2 | 3)
    }
}

// ------------------------------------------------------------ statistics ---

fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let pos = q * (sorted.len() - 1) as f64;
    let (i, frac) = (pos.floor() as usize, pos.fract());
    let next = sorted[(i + 1).min(sorted.len() - 1)];
    sorted[i] + (next - sorted[i]) * frac
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Percent per token, with its relative uncertainty, from every reading of
/// this limit (current and earlier windows; the rate carries across resets).
///
/// Consecutive readings in one window are merged into blocks that gained at
/// least 2%, so whole-percent rounding cannot dominate. The rate is the
/// weighted median of block rates (weight: recency × tokens), which ignores
/// blocks whose tokens are missing from the logs.
fn fit_rate(groups: &[Vec<(f64, f64)>], series: &Series, now: f64, tau: f64) -> Option<(f64, f64, usize)> {
    let mut blocks: Vec<(f64, f64)> = Vec::new(); // (rate, weight)
    let mut readings = 0;
    for points in groups {
        readings += points.len();
        let mut i = 0;
        while i + 1 < points.len() {
            let mut j = i + 1;
            while j + 1 < points.len() && points[j].1 - points[i].1 < 2.0 {
                j += 1;
            }
            let ((ta, ua), (tb, ub)) = (points[i], points[j]);
            let (dc, du) = (series.cum(tb) - series.cum(ta), ub - ua);
            if dc > 0.0 && du >= 0.0 {
                let w = (-(now - (ta + tb) / 2.0) / tau).exp() * dc;
                blocks.push((du / dc, w));
            }
            i = j;
        }
    }
    let total: f64 = blocks.iter().map(|b| b.1).sum();
    if blocks.is_empty() || total <= 0.0 {
        return None;
    }
    blocks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let wq = |q: f64| {
        let mut acc = 0.0;
        for b in &blocks {
            acc += b.1;
            if acc >= q * total {
                return b.0;
            }
        }
        blocks[blocks.len() - 1].0
    };
    let r = wq(0.5);
    if r <= 0.0 {
        return None;
    }
    // Spread of the middle half, scaled to a standard error.
    let neff = total.powi(2) / blocks.iter().map(|b| b.1 * b.1).sum::<f64>().max(1e-12);
    let iqr_sd = (wq(0.75) - wq(0.25)) / 1.35;
    let mut rel = (iqr_sd / r / neff.max(1.0).sqrt()).clamp(0.06, 0.5);
    if blocks.len() < 3 {
        rel = rel.max(0.25);
    }
    Some((r, rel, readings))
}


// ---------------------------------------------------------------- demand ---

/// Rationing pressure: 0 below 75% used, 1 at the limit.
fn pressure(u: f64) -> f64 {
    ((u - 75.0) / 25.0).clamp(0.0, 1.5)
}

/// Token demand as a continuous-time two-factor model, observed hourly:
///
///   λ(t) = s(hour of day) · e^{M(t) + F(t) − β·pressure(u)}      tokens/hour
///   dM = σ_M·dW₁                     slow level: your regime this week (random walk)
///   dF = −θ·F·dt + σ_F·dW₂            fast factor: sessions (Ornstein–Uhlenbeck)
///   ln(tokens[h] + c) − ln s[h] = M + F − β·pressure + ε,   ε ~ N(0, r)
///
/// A two-state Kalman filter splits each hour's surprise between the regime
/// and the session, so a heavy week lifts M while a single burst only lifts F
/// (which fades with half-life ln 2/θ). It runs over every logged hour, so the
/// forecast recalculates as the week goes. θ, σ_F, σ_M, r and β are fitted by
/// maximum a posteriori over a small grid. The forecast integrates λ to reset
/// in Monte Carlo with the exact OU transition and the hour noise ε.
struct Demand {
    theta: f64,
    sd_f: f64,
    q_m: f64,
    r: f64,
    beta: f64,
    c: f64,
    /// Filtered state (M, F) and its covariance.
    x: [f64; 2],
    p: [[f64; 2]; 2],
    /// Hour-of-day shape, mean 1 over the day.
    shape: [f64; 24],
}

type Fit = (f64, [f64; 2], [[f64; 2]; 2]);

/// Two-state Kalman pass; returns (log likelihood, state, covariance).
fn kalman2(obs: &[(f64, f64)], press: &[f64], th: (f64, f64, f64, f64, f64)) -> Fit {
    let (theta, sd_f, q_m, r, beta) = th;
    let a = (-theta).exp();
    let q_f = sd_f * sd_f * (1.0 - a * a);
    let mut x = [obs[0].0, 0.0];
    let mut p = [[4.0, 0.0], [0.0, sd_f * sd_f]];
    let mut ll = 0.0;
    for i in 0..obs.len() {
        if i > 0 {
            // Predict: M random walk, F decays.
            x[1] *= a;
            p = [[p[0][0] + q_m, a * p[0][1]], [a * p[1][0], a * a * p[1][1] + q_f]];
        }
        // Observe y = M + F − β·pressure + ε.
        let rr = r * obs[i].1;
        let s = p[0][0] + p[0][1] + p[1][0] + p[1][1] + rr;
        let e = obs[i].0 + beta * press[i] - x[0] - x[1];
        ll += -0.5 * ((std::f64::consts::TAU * s).ln() + e * e / s);
        let k = [(p[0][0] + p[0][1]) / s, (p[1][0] + p[1][1]) / s];
        x = [x[0] + k[0] * e, x[1] + k[1] * e];
        let (h0, h1) = (p[0][0] + p[1][0], p[0][1] + p[1][1]);
        p = [[p[0][0] - k[0] * h0, p[0][1] - k[0] * h1], [p[1][0] - k[1] * h0, p[1][1] - k[1] * h1]];
    }
    (ll, x, p)
}

impl Demand {
    /// `hours`: token counts for each hour up to now (the last one in
    /// progress, `frac` done); `hods`: their local hour; `press`: pressure.
    fn fit(hours: &[f64], hods: &[usize], press: &[f64], frac: f64) -> Option<Demand> {
        let n = hours.len();
        let mean = hours.iter().sum::<f64>() / n.max(1) as f64;
        if n < 24 || mean <= 0.0 {
            return None;
        }
        let c = 0.1 * mean;
        // Shape: share per local hour, recent days weighted up, shrunk to flat.
        let (mut sum, mut cnt) = ([0.0; 24], [0.0; 24]);
        for i in 0..n {
            let w = 0.97f64.powi((n - 1 - i) as i32 / 24);
            sum[hods[i]] += w * hours[i];
            cnt[hods[i]] += w;
        }
        let mut shape = [1.0; 24];
        for h in 0..24 {
            shape[h] = (sum[h] + 2.0 * mean) / (cnt[h] + 2.0) / mean;
        }
        let norm = shape.iter().sum::<f64>() / 24.0;
        for v in shape.iter_mut() {
            *v /= norm;
        }
        // Observations: the hour in progress counts at its pace, but noisier.
        let obs: Vec<(f64, f64)> = (0..n)
            .map(|i| {
                let last = i == n - 1;
                let y = if last { hours[i] / frac.max(0.05) } else { hours[i] };
                ((y + c).ln() - shape[hods[i]].ln(), if last { 1.0 / frac.max(0.05) } else { 1.0 })
            })
            .collect();
        let mut best: Option<(f64, Demand)> = None;
        for theta in [0.1f64, 0.3, 1.0] {
            for sd_f in [0.5, 1.0, 1.5, 2.0] {
                for q_m in [1e-4f64, 1e-3, 4e-3, 1.5e-2, 5e-2] {
                    for r in [0.3, 1.0, 2.0] {
                        for beta in [0.0, 1.0, 2.0] {
                            let (ll, x, p) = kalman2(&obs, press, (theta, sd_f, q_m, r, beta));
                            // Priors: session half-life ~2 h, regime drift ~0.15/day, β ~ 1.
                            let lp = ll - 0.5 * ((theta / 0.3).ln() / 1.2).powi(2)
                                - 0.5 * ((q_m / param("QM", 1.5e-2)).ln() / param("QM_SD", 3.0)).powi(2)
                                - 0.5 * ((beta - 1.0) / 0.7).powi(2);
                            if best.as_ref().is_none_or(|b| lp > b.0) {
                                best = Some((lp, Demand { theta, sd_f, q_m, r, beta, c, x, p, shape }));
                            }
                        }
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Draw a starting state from the filter's posterior (Cholesky of P).
    fn draw(&self, rng: &mut Rng) -> [f64; 2] {
        let l00 = self.p[0][0].max(0.0).sqrt();
        let l10 = if l00 > 0.0 { self.p[1][0] / l00 } else { 0.0 };
        let l11 = (self.p[1][1] - l10 * l10).max(0.0).sqrt();
        let (a, b) = (rng.normal(), rng.normal());
        [self.x[0] + l00 * a, self.x[1] + l10 * a + l11 * b]
    }

    /// Tokens over the next `dt` hours at local hour `hod`, stepping the
    /// state by the exact transition.
    fn step(&self, x: &mut [f64; 2], dt: f64, hod: usize, press: f64, rng: &mut Rng) -> f64 {
        let a = (-self.theta * dt).exp();
        x[0] += (self.q_m * dt).sqrt() * rng.normal();
        x[1] = a * x[1] + self.sd_f * (1.0 - a * a).sqrt() * rng.normal();
        let noise = self.r.sqrt() * rng.normal();
        ((x[0] + x[1] - self.beta * press + noise).exp() * self.shape[hod] - self.c).max(0.0) * dt
    }
}

// -------------------------------------------------------------- forecast ---

struct Forecast {
    start: f64,
    reset: f64,
    minutes: i64,
    used: f64,
    now_frac: f64,
    steps: usize,
    curve: Vec<f64>,
    lo: Vec<f64>,
    hi: Vec<f64>,
    p_out: f64,
    hits: [Option<f64>; 3],
    model: &'static str,
    rate: f64,
    rel: f64,
    readings: usize,
    /// Fitted demand (M, F, θ, σ_F, q_M, r, β, c) for the JSON output.
    demand: Option<(f64, f64, f64, f64, f64, f64, f64, f64)>,
}

impl Forecast {
    fn step_time(&self, k: usize) -> f64 {
        self.start + (self.reset - self.start) * k as f64 / self.steps as f64
    }
    /// Median, low and high at time `t` (linear between steps).
    fn at(&self, t: f64) -> (f64, f64, f64) {
        let x = ((t - self.start) / (self.reset - self.start) * self.steps as f64).clamp(0.0, self.steps as f64);
        let i = (x.floor() as usize).min(self.steps - 1);
        let f = x - i as f64;
        let lerp = |v: &[f64]| v[i] + (v[i + 1] - v[i]) * f;
        (lerp(&self.curve), lerp(&self.lo), lerp(&self.hi))
    }
    fn to_json(&self) -> Value {
        let int = |x: Option<f64>| x.map(|v| v.round() as i64);
        let last = self.steps;
        json!({
            "minutes": self.minutes,
            "start": self.start as i64,
            "reset": self.reset as i64,
            "used": self.used,
            "now_frac": (self.now_frac * 10_000.0).round() / 10_000.0,
            "projected": (self.curve[last] * 10.0).round() / 10.0,
            "projected_lo": (self.lo[last] * 10.0).round() / 10.0,
            "projected_hi": (self.hi[last] * 10.0).round() / 10.0,
            "hits_at": int(self.hits[1]),
            "hits_early": int(self.hits[0]),
            "hits_late": int(self.hits[2]),
            "p_out": (self.p_out * 100.0).round() / 100.0,
            "curve": self.curve.iter().map(|&x| round2(x)).collect::<Vec<_>>(),
            "curve_lo": self.lo.iter().map(|&x| round2(x)).collect::<Vec<_>>(),
            "curve_hi": self.hi.iter().map(|&x| round2(x)).collect::<Vec<_>>(),
            "model": {"kind": self.model, "pct_per_mtok": round2(self.rate * 1e6),
                      "rate_sd": round2(self.rel), "readings": self.readings,
                      "demand": self.demand.map(|(m, fz, theta, sd_f, q_m, r, beta, c)| json!({
                          "regime_mtok_h": round2(((m + (sd_f * sd_f + r) / 2.0).exp() - c).max(0.0) / 1e6),
                          "session": round2(fz), "session_half_life_h": round2(std::f64::consts::LN_2 / theta),
                          "regime_drift_day": round2((q_m * 24.0).sqrt()), "hour_noise": round2(r.sqrt()),
                          "rationing": beta}))},
        })
    }
}

/// Past days as 24 hourly values, oldest first, with each day's number.
fn past_days(series: &Series, clock: &Clock, today: i64) -> Vec<(i64, [f64; 24])> {
    let first = clock.day(series.start_hour as f64 * 3600.0) + 1;
    let all: Vec<(i64, [f64; 24])> = (first..today)
        .map(|d| {
            let mut hours = [0.0; 24];
            let base = (clock.day_start(d) / 3600.0).round() as i64;
            for (h, slot) in hours.iter_mut().enumerate() {
                *slot = series.hour(base + h as i64);
            }
            (d, hours)
        })
        .collect();
    // Days before the tool was first used say nothing about demand.
    let active = all.iter().position(|(_, h)| h.iter().sum::<f64>() > 0.0).unwrap_or(all.len());
    all[active..].to_vec()
}

fn pick_day(days: &[(i64, [f64; 24])], weights: &[f64], rng: &mut Rng) -> usize {
    let total: f64 = weights.iter().sum();
    let mut x = rng.unit() * total;
    for (i, w) in weights.iter().enumerate() {
        x -= w;
        if x <= 0.0 {
            return i;
        }
    }
    days.len() - 1
}

fn forecast(window: &Window, series: &Series, readings: &[Reading], now: f64, clock: &Clock) -> Option<Forecast> {
    let span = window.minutes as f64 * 60.0;
    let (reset, used) = (window.reset, window.used.clamp(0.0, 200.0));
    let start = reset - span;
    if !(start < now && now < reset) {
        return None;
    }
    let weekly = window.minutes >= 1440;
    let steps = if weekly { 84 } else { 30 };
    // Known points: the window start at 0%, readings from this window, and now.
    let mut points = vec![(start, 0.0)];
    for r in readings {
        if r.minutes == window.minutes && (r.reset - reset).abs() <= 900.0 && r.t > start && r.t < now - 60.0 {
            points.push((r.t, r.used));
        }
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points.push((now, used));
    // Usage never falls inside a window: drop readings above a later one.
    let mut clean: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for p in points.into_iter().rev() {
        if clean.last().is_none_or(|l: &(f64, f64)| p.1 <= l.1 + 0.01) {
            clean.push(p);
        }
    }
    clean.reverse();
    let points = clean;
    let readings_used = points.len().saturating_sub(2);

    let mut f = Forecast {
        start,
        reset,
        minutes: window.minutes,
        used,
        now_frac: (now - start) / span,
        steps,
        curve: vec![0.0; steps + 1],
        lo: vec![0.0; steps + 1],
        hi: vec![0.0; steps + 1],
        p_out: 0.0,
        hits: [None; 3],
        model: "pace",
        rate: 0.0,
        rel: 0.0,
        readings: readings_used,
        demand: None,
    };
    let seed = (reset as u64) ^ ((now as u64) / 3600);
    let mut rng = Rng::new(seed);
    let mut paths = vec![vec![0.0; SIMS]; steps + 1];
    let mut hit_times: Vec<f64> = Vec::new();

    let fit = if weekly {
        // Every window of this limit seen so far, each from its own start at 0%.
        let mut groups: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut keys: Vec<f64> = Vec::new();
        for r in readings.iter().filter(|r| r.minutes == window.minutes && r.t < now - 60.0) {
            if (r.reset - reset).abs() <= 900.0 {
                continue; // the current window is added below, cleaned
            }
            let g = match keys.iter().position(|k| (k - r.reset).abs() <= 900.0) {
                Some(g) => g,
                None => {
                    keys.push(r.reset);
                    groups.push(vec![(r.reset - span, 0.0)]);
                    groups.len() - 1
                }
            };
            if groups[g].last().is_none_or(|l| r.used >= l.1 && r.t > l.0) {
                groups[g].push((r.t, r.used));
            }
        }
        groups.push(points.clone());
        fit_rate(&groups, series, now, rate_tau())
    } else {
        None
    };
    let today = clock.day(now);
    let days = past_days(series, clock, today);
    let use_tokens = fit.is_some() && days.iter().any(|(_, h)| h.iter().sum::<f64>() > 0.0);

    // Past: readings joined by the token curve between them.
    for k in 0..=steps {
        let t = f.step_time(k);
        if t > now {
            break;
        }
        let j = points.iter().position(|p| p.0 >= t).unwrap_or(points.len() - 1).max(1);
        let ((ta, ua), (tb, ub)) = (points[j - 1], points[j]);
        let dc = series.cum(tb) - series.cum(ta);
        let frac = if use_tokens && dc > 0.0 {
            (series.cum(t) - series.cum(ta)) / dc
        } else if tb > ta {
            (t - ta) / (tb - ta)
        } else {
            1.0
        };
        let v = ua + (ub - ua) * frac.clamp(0.0, 1.0);
        for s in paths[k].iter_mut() {
            *s = v;
        }
    }
    let first_future = (0..=steps).find(|&k| f.step_time(k) > now).unwrap_or(steps + 1);

    // Percent used at any past time, from this limit's readings (all windows).
    let usage_at = |t: f64| -> f64 {
        let mut best: Option<(f64, f64)> = None; // (t, used) of the last reading at or before t
        let mut win_reset = None;
        for r in readings.iter().filter(|r| r.minutes == window.minutes && r.t <= t) {
            best = Some((r.t, r.used));
            win_reset = Some(r.reset);
        }
        if t >= start {
            return points.iter().rev().find(|p| p.0 <= t).map_or(0.0, |p| p.1);
        }
        match (best, win_reset) {
            (Some((_, u)), Some(rs)) if t < rs => u,
            _ => 0.0,
        }
    };
    let demand = if use_tokens && param("REPLAY", 0.0) == 0.0 {
        // Every logged hour from the first active one up to now.
        let now_h = (now / 3600.0).floor() as i64;
        let first = (series.start_hour..=now_h).find(|&h| series.hour(h) > 0.0).unwrap_or(now_h);
        let hours: Vec<f64> = (first..=now_h).map(|h| series.hour(h)).collect();
        let hods: Vec<usize> = (first..=now_h).map(|h| clock.hour_of_day(h as f64 * 3600.0)).collect();
        let press: Vec<f64> = (first..=now_h).map(|h| pressure(usage_at(h as f64 * 3600.0))).collect();
        Demand::fit(&hours, &hods, &press, ((now % 3600.0) / 3600.0).max(0.05))
    } else {
        None
    };
    // Mixture: part of the paths from the two-factor model, the rest from
    // replayed real days. Each covers the other's blind spot (backtested).
    let n_ou = if demand.is_some() && fit.is_some() {
        ((1.0 - param("MIX", 0.5)) * SIMS as f64).round() as usize
    } else {
        0
    };
    if let (Some(dm), Some((rate, rel, _))) = (&demand, fit) {
        f.model = "ou-hourly";
        f.rate = rate;
        f.rel = rel;
        f.demand = Some((dm.x[0], dm.x[1], dm.theta, dm.sd_f, dm.q_m, dm.r, dm.beta, dm.c));
        for sim in 0..n_ou {
            let r = rate * (rel * rng.normal()).exp();
            // Start from the filter's posterior for Z now.
            let mut z = dm.draw(&mut rng);
            let mut u = used;
            let mut t = now;
            let mut k = first_future;
            let mut hit = None;
            while t < reset && k <= steps {
                let edge = (((t / 3600.0).floor() + 1.0) * 3600.0).min(reset);
                let dt = (edge - t) / 3600.0;
                let du = r * dm.step(&mut z, dt, clock.hour_of_day(t), pressure(u), &mut rng);
                while k <= steps && f.step_time(k) <= edge {
                    let tk = f.step_time(k);
                    paths[k][sim] = u + du * ((tk - t) / (edge - t)).clamp(0.0, 1.0);
                    k += 1;
                }
                if hit.is_none() && u < 100.0 && u + du >= 100.0 {
                    hit = Some(t + (edge - t) * (100.0 - u) / du.max(1e-12));
                }
                u += du;
                t = edge;
            }
            while k <= steps {
                paths[k][sim] = u;
                k += 1;
            }
            if let Some(h) = hit {
                hit_times.push(h);
            }
        }
    }
    if use_tokens && n_ou < SIMS {
        let (rate, rel, _) = fit.unwrap_or((0.0, 0.0, 0));
        f.model = if n_ou > 0 { "kalman+replay" } else { "replay" };
        f.rate = rate;
        f.rel = rel;
        let mean_day = days.iter().map(|(_, h)| h.iter().sum::<f64>()).sum::<f64>() / days.len() as f64;
        // Demand level: this window's own pace, shrunk towards the past days
        // while the window is young. Past days keep the hour-of-day shape and
        // the day-to-day spread.
        let elapsed_days = ((now - start) / 86_400.0).max(0.05);
        let window_day = (series.cum(now) - series.cum(start)) / elapsed_days;
        let recent_day = series.cum(now) - series.cum(now - 86_400.0);
        let prior = param("PRIOR", 0.25);
        let longer = (prior * mean_day + elapsed_days * window_day) / (prior + elapsed_days);
        let level = param("RECENT", 0.0) * recent_day + (1.0 - param("RECENT", 0.0)) * longer;
        let level_scale = if mean_day > 0.0 { level / mean_day } else { 1.0 };
        // Young windows know little about this week: widen the spread.
        let demand_sd = param("DEMAND_SD", 0.5) + 0.4 * (-elapsed_days).exp();
        // With few past days the hour-of-day shape is mostly noise: mix in a
        // flat share that fades as history grows.
        let flat = param("FLAT", 2.0) / (param("FLAT", 2.0) + days.len() as f64);
        let (taper_from, taper_floor) = (param("TAPER_FROM", 75.0), param("TAPER_FLOOR", 0.35));
        let day_start = clock.day_start(today);
        let today_so_far = series.cum(now) - series.cum(day_start);
        let hod_now = clock.hour_of_day(now);
        let hour_frac = ((now + clock.offset) % 3600.0) / 3600.0;
        for sim in n_ou..SIMS {
            // Median-centred, so the middle path keeps the fitted rate and level.
            let r = rate * (rel * rng.normal()).exp();
            // Demand is bursty: each path gets its own busy or quiet level.
            let demand = (demand_sd * rng.normal()).exp();
            let mut u = used;
            let mut t = now;
            let mut k = first_future;
            let mut hit = None;
            let mut day = today;
            let weights_for = |d: i64| -> Vec<f64> {
                days.iter()
                    .map(|(src, _)| {
                        let age = (today - src) as f64;
                        let kind = if clock.weekend(*src) == clock.weekend(d) { 1.0 } else { 0.5 };
                        DAY_DECAY.powf(age - 1.0) * kind
                    })
                    .collect()
            };
            let mut src = pick_day(&days, &weights_for(day), &mut rng);
            // Rest of today: scale the replayed day by today's level so far.
            let src_so_far: f64 = days[src].1[..hod_now].iter().sum::<f64>() + days[src].1[hod_now] * hour_frac;
            let smooth = mean_day / 24.0 * 2.0 + 1.0;
            let mut scale = ((today_so_far + smooth) / (src_so_far + smooth)).clamp(0.4, 2.5).sqrt();
            while t < reset && k <= steps {
                let d = clock.day(t);
                if d != day {
                    day = d;
                    src = pick_day(&days, &weights_for(day), &mut rng);
                    scale = 1.0;
                }
                let edge = ((t / 3600.0).floor() + 1.0) * 3600.0;
                let edge = edge.min(reset);
                let shaped = (1.0 - flat) * days[src].1[clock.hour_of_day(t)] + flat * mean_day / 24.0;
                let tokens = shaped * scale * level_scale * (edge - t) / 3600.0;
                // People ration near the limit: demand tapers above taper_from.
                let taper = if u > taper_from {
                    (1.0 - (u - taper_from) / (100.0 - taper_from) * (1.0 - taper_floor)).max(taper_floor)
                } else {
                    1.0
                };
                let du = r * tokens * demand * taper;
                while k <= steps && f.step_time(k) <= edge {
                    let tk = f.step_time(k);
                    paths[k][sim] = u + du * ((tk - t) / (edge - t)).clamp(0.0, 1.0);
                    k += 1;
                }
                if hit.is_none() && u < 100.0 && u + du >= 100.0 {
                    hit = Some(t + (edge - t) * (100.0 - u) / du);
                }
                u += du;
                t = edge;
            }
            while k <= steps {
                paths[k][sim] = u;
                k += 1;
            }
            if let Some(h) = hit {
                hit_times.push(h);
            }
        }
    } else if !use_tokens {
        // Pace: blend the recent pace (last 90 min of readings, or the last
        // few hours for a week) with the average pace since the window start.
        let avg = used / (now - start).max(600.0);
        let look = if weekly { 6.0 * 3600.0 } else { 90.0 * 60.0 };
        let recent = points
            .iter()
            .find(|p| p.0 >= now - look && now - p.0 >= 600.0)
            .map(|p| (used - p.1) / (now - p.0))
            .unwrap_or(avg);
        let rate = 0.6 * recent.max(0.0) + 0.4 * avg;
        f.rate = rate;
        f.rel = 0.45;
        for sim in 0..SIMS {
            let r = rate * (0.45 * rng.normal() - 0.1).exp();
            for (k, path) in paths.iter_mut().enumerate().skip(first_future) {
                path[sim] = used + r * (f.step_time(k) - now);
            }
            if used < 100.0 && r > 0.0 {
                let h = now + (100.0 - used) / r;
                if h < reset {
                    hit_times.push(h);
                }
            }
        }
    }

    // Hedge with plain pace (used so far, extended in a straight line). Pace
    // is hard to beat when demand is bursty; the blend weight is backtested.
    let blend = param("BLEND", 0.0);
    if f.model != "pace" && blend > 0.0 {
        let pace = used / (now - start).max(600.0);
        for (k, path) in paths.iter_mut().enumerate().skip(first_future) {
            let straight = used + pace * (f.step_time(k) - now);
            for v in path.iter_mut() {
                *v = (1.0 - blend) * *v + blend * straight;
            }
        }
        hit_times.clear();
        for sim in 0..SIMS {
            if let Some(k) = (first_future..=steps).find(|&k| paths[k][sim] >= 100.0) {
                let prev = if k > first_future { paths[k - 1][sim] } else { used };
                let (t0, t1) = (if k > first_future { f.step_time(k - 1) } else { now }, f.step_time(k));
                let x = ((100.0 - prev) / (paths[k][sim] - prev).max(1e-9)).clamp(0.0, 1.0);
                hit_times.push(t0 + (t1 - t0) * x);
            }
        }
    }
    for (k, path) in paths.iter_mut().enumerate() {
        path.sort_by(f64::total_cmp);
        f.curve[k] = quantile(path, 0.5);
        f.lo[k] = quantile(path, 0.1);
        f.hi[k] = quantile(path, 0.9);
    }
    if used >= 100.0 {
        f.p_out = 1.0;
        f.hits = [Some(now); 3];
    } else {
        hit_times.sort_by(f64::total_cmp);
        f.p_out = hit_times.len() as f64 / SIMS as f64;
        for (slot, q) in [0.1, 0.5, 0.9].into_iter().enumerate() {
            let i = (q * SIMS as f64) as usize;
            f.hits[slot] = hit_times.get(i).copied();
        }
    }
    Some(f)
}

// ------------------------------------------------------------------ main ---

struct Input {
    now: f64,
    clock: Clock,
    series: Vec<(&'static str, Series)>,
    readings: Vec<Vec<Reading>>,
    windows: Vec<Vec<Window>>,
}

const PROVIDERS: [&str; 4] = ["claude", "claude2", "codex", "antigravity"];

fn parse(doc: &Value) -> Input {
    let now = num(&doc["now"]).unwrap_or(0.0);
    let start_hour = doc["start_hour"].as_i64().unwrap_or(0);
    Input {
        now,
        clock: Clock { offset: num(&doc["utc_offset"]).unwrap_or(0.0) },
        series: PROVIDERS.iter().map(|&n| (n, parse_series(&doc["series"][n], start_hour, now))).collect(),
        readings: PROVIDERS.iter().map(|&n| parse_readings(&doc["readings"][n])).collect(),
        windows: PROVIDERS.iter().map(|&n| parse_windows(&doc["windows"][n])).collect(),
    }
}

fn run(input: &Input) -> Value {
    let mut out = serde_json::Map::new();
    for (i, (name, series)) in input.series.iter().enumerate() {
        let mut windows = serde_json::Map::new();
        for w in &input.windows[i] {
            if let Some(f) = forecast(w, series, &input.readings[i], input.now, &input.clock) {
                windows.insert(if w.minutes >= 1440 { "weekly" } else { "session" }.into(), f.to_json());
            }
        }
        out.insert((*name).into(), Value::Object(windows));
    }
    Value::Object(out)
}

/// Replay history: forecast from each past point with only what was known
/// then, and compare with later readings. Linear pace is the baseline.
fn score(input: &Input) -> Value {
    let buckets = [(12.0, "≤12h"), (24.0, "≤24h"), (48.0, "≤48h"), (96.0, "≤96h"), (f64::MAX, ">96h")];
    let mut report = serde_json::Map::new();
    for (i, (name, series)) in input.series.iter().enumerate() {
        // [n, model abs err, pace abs err, model signed err, inside band]
        let mut stats = vec![[0.0f64; 5]; buckets.len()];
        let mut origins = 0;
        let readings: Vec<Reading> = input.readings[i].iter().copied().filter(|r| r.minutes >= 1440).collect();
        let mut last_origin = f64::MIN;
        for (oi, o) in readings.iter().enumerate() {
            let start = o.reset - o.minutes as f64 * 60.0;
            if o.t - last_origin < 6.0 * 3600.0 || o.t - start < 6.0 * 3600.0 || o.reset - o.t < 6.0 * 3600.0 {
                continue;
            }
            // Only what was known at the origin.
            let oh = (o.t / 3600.0).floor() as i64;
            let mut v = series.v.clone();
            for h in oh + 1..series.start_hour + v.len() as i64 {
                v[(h - series.start_hour) as usize] = 0.0;
            }
            let known = Series::new(series.start_hour, v, o.t);
            let window = Window { minutes: o.minutes, used: o.used, reset: o.reset };
            let Some(f) = forecast(&window, &known, &readings[..oi], o.t, &input.clock) else { continue };
            last_origin = o.t;
            origins += 1;
            let mut last_target = o.t;
            for r in &readings[oi + 1..] {
                if (r.reset - o.reset).abs() > 900.0 || r.minutes != o.minutes {
                    continue;
                }
                if r.t - last_target < 3600.0 {
                    continue;
                }
                last_target = r.t;
                let (mid, lo, hi) = f.at(r.t);
                let pace = o.used * (r.t - start) / (o.t - start);
                let hours = (r.t - o.t) / 3600.0;
                if std::env::var_os("HERDR_FORECAST_DEBUG").is_some() {
                    let dm = f.demand.map(|(m, fz, theta, sd_f, q_m, r, beta, c)| format!(
                        "regime {:.2}M/h session {fz:+.2} hl {:.1}h sdF {sd_f} drift/day {:.2} r {r} beta {beta}",
                        ((m + (sd_f * sd_f + r) / 2.0).exp() - c) / 1e6, std::f64::consts::LN_2 / theta, (q_m * 24.0).sqrt())).unwrap_or_default();
                    eprintln!("{name} origin {:.0} used {:.0} rate {:.2}%/M +{hours:.0}h: model {mid:.1} [{lo:.1},{hi:.1}] pace {pace:.1} actual {:.1} | {dm}",
                        (o.t - start) / 3600.0, o.used, f.rate * 1e6, r.used);
                }
                let b = buckets.iter().position(|(h, _)| hours <= *h).unwrap_or(buckets.len() - 1);
                let s = &mut stats[b];
                s[0] += 1.0;
                s[1] += (mid.min(100.0) - r.used).abs();
                s[2] += (pace.min(100.0) - r.used).abs();
                s[3] += mid.min(100.0) - r.used;
                s[4] += f64::from(u8::from(lo - 0.5 <= r.used && r.used <= hi + 0.5));
            }
        }
        let rows: Vec<Value> = buckets
            .iter()
            .zip(&stats)
            .filter(|(_, s)| s[0] > 0.0)
            .map(|((_, label), s)| {
                json!({"horizon": label, "n": s[0], "mae_model": round2(s[1] / s[0]),
                       "mae_pace": round2(s[2] / s[0]), "bias_model": round2(s[3] / s[0]),
                       "band_cover": round2(s[4] / s[0])})
            })
            .collect();
        report.insert((*name).into(), json!({"origins": origins, "readings": readings.len(), "horizons": rows}));
    }
    Value::Object(report)
}

fn main() {
    let mut text = String::new();
    if std::io::stdin().read_to_string(&mut text).is_err() {
        std::process::exit(2);
    }
    let Ok(doc) = serde_json::from_str::<Value>(&text) else {
        eprintln!("herdr-forecast: input is not JSON");
        std::process::exit(2);
    };
    let input = parse(&doc);
    let out = if std::env::args().any(|a| a == "--score") { score(&input) } else { run(&input) };
    println!("{out}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(per_hour: f64, days: usize, used: f64, elapsed_h: f64, readings: Vec<Reading>) -> (Input, Window) {
        let now = 1_800_000_000.0_f64;
        let hours = days * 24;
        let start_hour = (now / 3600.0).floor() as i64 - hours as i64 + 1;
        let series = Series::new(start_hour, vec![per_hour; hours], now);
        let window = Window { minutes: 10080, used, reset: now - elapsed_h * 3600.0 + 7.0 * 86400.0 };
        let input = Input {
            now,
            clock: Clock { offset: 36000.0 },
            series: vec![("claude", series.clone()), ("codex", series)],
            readings: vec![readings, vec![]],
            windows: vec![vec![], vec![]],
        };
        (input, window)
    }

    #[test]
    fn steady_use_projects_the_straight_line() {
        // 1M tokens an hour at 1%/Mtok; 48 h in → 48%.
        let (inp, w) = input(1e6, 14, 48.0, 48.0, vec![]);
        let f = forecast(&w, &inp.series[0].1, &inp.readings[0], inp.now, &inp.clock).unwrap();
        assert_eq!(f.model, "kalman+replay");
        assert!((f.rate * 1e6 - 1.0).abs() < 0.02, "{}", f.rate);
        // A straight line reaches 75% in 27 h, then use tapers near the limit.
        let at = |h: f64| f.at(inp.now + h * 3600.0).0;
        assert!((at(20.0) - 68.0).abs() < 5.0, "{}", at(20.0));
        let hit = (f.hits[1].unwrap() - inp.now) / 3600.0;
        assert!((52.0..100.0).contains(&hit), "{hit}");
        assert!(f.p_out > 0.5);
        assert!(f.lo.iter().zip(&f.curve).zip(&f.hi).all(|((l, m), h)| l <= m && m <= h));
    }

    #[test]
    fn recent_readings_set_the_rate() {
        // Readings every 6 h over the last 2 days at 2%/Mtok.
        let now = 1_800_000_000.0;
        let reset = now - 72.0 * 3600.0 + 7.0 * 86400.0;
        let readings = (1..=8).map(|k| Reading { t: now - k as f64 * 6.0 * 3600.0, minutes: 10080,
            used: 96.0 - k as f64 * 12.0, reset }).collect();
        let (inp, w) = input(1e6, 14, 96.0, 72.0, readings);
        let f = forecast(&w, &inp.series[0].1, &inp.readings[0], inp.now, &inp.clock).unwrap();
        assert!((f.rate * 1e6 - 2.0).abs() < 0.1, "{}", f.rate * 1e6);
        assert_eq!(f.readings, 8);
    }

    /// Same history, then either carry on or stop for `quiet` hours; tokens
    /// and readings stay consistent (1%/Mtok, readings every 3 h).
    fn after(quiet: usize) -> Forecast {
        let now = 1_800_000_000.0_f64;
        let hours = 14 * 24;
        let start_hour = (now / 3600.0).floor() as i64 - hours as i64 + 1;
        let mut v = vec![0.5e6; hours];
        for x in v.iter_mut().rev().take(quiet) {
            *x = 0.0;
        }
        let series = Series::new(start_hour, v, now);
        let start = now - 72.0 * 3600.0;
        let reset = start + 7.0 * 86_400.0;
        let readings: Vec<Reading> = (1..24)
            .map(|k| {
                let t = start + k as f64 * 3.0 * 3600.0;
                Reading { t, minutes: 10080, used: series.cum(t) - series.cum(start), reset }
            })
            .map(|mut r| {
                r.used /= 1e6;
                r
            })
            .collect();
        let used = (series.cum(now) - series.cum(start)) / 1e6;
        let window = Window { minutes: 10080, used, reset };
        let clock = Clock { offset: 36_000.0 };
        forecast(&window, &series, &readings, now, &clock).unwrap()
    }

    #[test]
    fn backing_off_lowers_the_forecast_within_hours() {
        let steady = after(0);
        let (quiet6, quiet24) = (after(6), after(24));
        let gain = |f: &Forecast| f.curve[84] - f.used;
        // Still at 1%/Mtok after the pause, not a higher rate.
        assert!((quiet24.rate * 1e6 - 1.0).abs() < 0.1, "{}", quiet24.rate * 1e6);
        // Six quiet hours already lower the rest of the week; a quiet day more so.
        assert!(gain(&quiet6) < gain(&steady) * 0.97, "{} vs {}", gain(&quiet6), gain(&steady));
        assert!(gain(&quiet24) < gain(&quiet6), "{} vs {}", gain(&quiet24), gain(&quiet6));
        eprintln!("rest-of-week gain: steady {:.1}, quiet 6 h {:.1}, quiet 24 h {:.1}",
            gain(&steady), gain(&quiet6), gain(&quiet24));
    }

    #[test]
    fn quiet_week_stays_under_the_limit() {
        let (inp, w) = input(1e5, 14, 10.0, 96.0, vec![]);
        let f = forecast(&w, &inp.series[0].1, &inp.readings[0], inp.now, &inp.clock).unwrap();
        assert!(f.p_out < 0.05 && f.hits[1].is_none());
        assert!(f.curve[84] < 20.0, "{}", f.curve[84]);
    }

    #[test]
    fn no_tokens_falls_back_to_pace() {
        let (inp, w) = input(0.0, 14, 30.0, 84.0, vec![]);
        let f = forecast(&w, &inp.series[0].1, &inp.readings[0], inp.now, &inp.clock).unwrap();
        assert_eq!(f.model, "pace");
        assert!((f.curve[84] - 60.0).abs() < 10.0, "{}", f.curve[84]);
    }
}
