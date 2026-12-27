"""Run-level statistics. The unit of analysis is one run (one lap), never one frame.

Frames inside a run are strongly autocorrelated, so a confidence interval built from frames
as if they were independent is far too narrow. Each run is reduced to its metrics first and
only those per-run values are compared.
"""
import math
from itertools import product
from statistics import mean, median, stdev

ORDER = ("A1", "B1", "B2", "A2", "A3", "B3", "B4", "A4")


# ---- Student t without third-party packages ---------------------------------------------
def _betacf(a, b, x):
    tiny, qab, qap, qam = 1e-300, a + b, a + 1, a - 1
    c, d = 1.0, 1 - qab * x / qap
    d = 1 / (d if abs(d) > tiny else tiny)
    h = d
    for m in range(1, 400):
        m2 = 2 * m
        for aa in (m * (b - m) * x / ((qam + m2) * (a + m2)),
                   -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2))):
            d = 1 + aa * d
            d = 1 / (d if abs(d) > tiny else tiny)
            c = 1 + aa / c
            c = c if abs(c) > tiny else tiny
            delta = d * c
            h *= delta
        if abs(delta - 1) < 1e-15:
            break
    return h


def _betai(a, b, x):
    if x <= 0:
        return 0.0
    if x >= 1:
        return 1.0
    front = math.exp(math.lgamma(a + b) - math.lgamma(a) - math.lgamma(b)
                     + a * math.log(x) + b * math.log(1 - x))
    if x < (a + 1) / (a + b + 2):
        return front * _betacf(a, b, x) / a
    return 1 - front * _betacf(b, a, 1 - x) / b


def t_cdf(t, df):
    tail = 0.5 * _betai(df / 2, 0.5, df / (df + t * t))
    return 1 - tail if t > 0 else tail


def t_quantile(p, df):
    lo, hi = -1e3, 1e3
    for _ in range(200):
        mid = (lo + hi) / 2
        if t_cdf(mid, df) < p:
            lo = mid
        else:
            hi = mid
    return (lo + hi) / 2


# ---- paired effects ----------------------------------------------------------------------
def paired_effects(values):
    """Percent effects 100*ln(B/A) for the adjacent pairs of each ABBA block.

    A1 B1 B2 A2 gives the pairs (A1, B1) and (A2, B2). The first pair sees B after A and the
    second sees B before A, so a steady drift across the block cancels in the block mean.
    """
    names = [n for n in ORDER if n in values]
    if len(names) not in (4, 8) or names != list(ORDER[:len(names)]):
        raise ValueError("need A1 B1 B2 A2 and optionally A3 B3 B4 A4")
    effects = []
    for i in range(1, len(names) // 2 + 1):
        effects.append(100 * math.log(values[f"B{i}"] / values[f"A{i}"]))
    blocks = [mean(effects[i:i + 2]) for i in range(0, len(effects), 2)]
    return effects, blocks


def sign_flip_p(effects):
    """Exact two-sided sign-flip p-value for the mean. Its smallest possible value is
    2 / 2**n: 0.125 with four pairs, 0.0078 with eight. Four pairs can never reach 0.05."""
    observed = abs(mean(effects))
    hits = sum(abs(mean(s * e for s, e in zip(signs, effects))) >= observed - 1e-12
               for signs in product((1, -1), repeat=len(effects)))
    return hits / 2 ** len(effects)


def hodges_lehmann(effects):
    walsh = [(a + b) / 2 for i, a in enumerate(effects) for b in effects[i:]]
    return median(walsh)


def t_interval(effects, confidence=0.95):
    n = len(effects)
    se = stdev(effects) / math.sqrt(n)
    half = t_quantile(1 - (1 - confidence) / 2, n - 1) * se
    return mean(effects) - half, mean(effects) + half


def tost(effects, margin, alpha=0.05):
    """Two one-sided tests. Equivalent only when the whole (1 - 2*alpha) interval lies inside
    +-margin. A wide interval is 'not shown equivalent', which is not 'different'."""
    n = len(effects)
    se = stdev(effects) / math.sqrt(n)
    m = mean(effects)
    if se == 0:
        p_low = p_high = 0.0 if abs(m) < margin else 1.0
    else:
        p_low = 1 - t_cdf((m + margin) / se, n - 1)
        p_high = t_cdf((m - margin) / se, n - 1)
    lo, hi = t_interval(effects, 1 - 2 * alpha) if se else (m, m)
    return {"mean": m, "ci90": (lo, hi), "p": max(p_low, p_high),
            "equivalent": max(p_low, p_high) < alpha, "margin": margin, "pairs": n}


def tost_power(sd_pairs, margin, pairs, alpha=0.05, true_diff=0.0):
    """Approximate power of the paired TOST (central-t approximation)."""
    if pairs < 2:
        return 0.0
    se = sd_pairs / math.sqrt(pairs)
    crit = t_quantile(1 - alpha, pairs - 1)
    upper = t_cdf((margin - true_diff) / se - crit, pairs - 1)
    lower = t_cdf((margin + true_diff) / se - crit, pairs - 1)
    return max(0.0, upper + lower - 1)


def tost_pairs_needed(sd_pairs, margin, power=0.8, alpha=0.05, most=200):
    for pairs in range(2, most + 1):
        if tost_power(sd_pairs, margin, pairs, alpha) >= power:
            return pairs
    return None


def detectable_effect(sd_pairs, pairs, power=0.8, alpha=0.05):
    """Smallest true effect a two-sided paired t test finds with the given power."""
    df = pairs - 1
    return (t_quantile(1 - alpha / 2, df) + t_quantile(power, df)) * sd_pairs / math.sqrt(pairs)


def summarize(values, min_gain_pct, higher_is_better=True):
    """One metric of one ABBA comparison: the repository's block rule plus uncertainty."""
    effects, blocks = paired_effects(values)
    a = [values[n] for n in values if n.startswith("A")]
    sign = 1 if higher_is_better else -1
    gain = sign * mean(effects)
    baseline_range_pct = 100 * (max(a) - min(a)) / median(a)
    both = all(sign * b > 0 for b in blocks)
    out = {"effects_pct": effects, "block_effects_pct": blocks, "mean_effect_pct": mean(effects),
           "hodges_lehmann_pct": hodges_lehmann(effects), "baseline_range_pct": baseline_range_pct,
           "sign_flip_p": sign_flip_p(effects), "min_possible_p": 2 / 2 ** len(effects),
           "ci95_pct": t_interval(effects)}
    out["gain_shown"] = bool(both and gain > max(min_gain_pct, baseline_range_pct))
    return out


# ---- the repository's screening limits, on run-level medians ---------------------------
LIMITS = {"mean_fps": (3.0, True), "p95_ms": (8.0, False), "p99_ms": (12.0, False), "p999_ms": (15.0, False)}
HITCH_LIMITS = {"h50": 3.0, "h100": 0.5, "h500": 0.0}        # extra events per minute; any extra 500 ms


def assess(runs):
    """`runs`: name -> metrics of scored runs in ABBA order. Returns status, the failed
    limits and per-metric summaries. Same limits as the protocol; uncertainty added."""
    arms = {side: [m for n, m in runs.items() if n.startswith(side)] for side in "AB"}
    failures, table = [], {}
    for key, (limit, higher) in LIMITS.items():
        a, b = (median(m[key] for m in arms[s]) for s in "AB")
        loss = 100 * (a - b) / a if higher else 100 * (b - a) / a
        table[key] = dict(A=a, B=b, loss_pct=loss, **summarize({n: m[key] for n, m in runs.items()}, limit, higher))
        if loss > limit:
            failures.append(key)
    for key, limit in HITCH_LIMITS.items():
        rate = {s: 60 * sum(m[key] for m in arms[s]) / sum(m["seconds"] for m in arms[s]) for s in "AB"}
        extra = rate["B"] - rate["A"]
        table[key] = dict(A=rate["A"], B=rate["B"], extra_per_min=extra)
        more = sum(m[key] for m in arms["B"]) > sum(m[key] for m in arms["A"])
        if (key == "h500" and more) or (key != "h500" and extra > limit):
            failures.append(key)
    return {"status": "REGRESSION" if failures else "TIMING_CLEAR", "failures": failures, "table": table}
