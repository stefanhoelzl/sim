"""Compares floor((n x P + O) / Q) with today's result, the edges of clock B whose instants are at or before the instant
of the core's cycle n (crates/sim/src/time.rs): an instant is the exact edge rounded up to a whole picosecond."""
import random
from fractions import Fraction as F
from math import ceil, floor, gcd, lcm

T = 10**12


def compare(core, b, anchors=(F(0), F(0)), n_max=10**9, tries=400, rng=random.Random(1)):
    """(comparisons, differences, the largest difference) of the clocks CORE and B, in Hz."""
    (pc, pb), (ac, ab) = (F(T, core), F(T, b)), anchors
    ratio, offset = pc / pb, (ac - ab) / pb
    q = lcm(ratio.denominator, offset.denominator)
    p, o = int(ratio * q), int(offset * q)
    near = []
    for _ in range(tries):  # the core's cycles beside an edge of B, where the two can differ, and any others
        k = rng.randrange(1, max(2, floor(n_max * ratio)))
        n = floor((ab + k * pb - ac) / pc)
        near += [n - 1, n, n + 1, n + 2, rng.randrange(n_max)]
    done = wrong = worst = 0
    for n in near:
        if n < 0 or ac + n * pc < ab:
            continue
        today = floor((ceil(ac + n * pc) - ab) / pb)
        direct = (n * p + o) // q
        done += 1
        if today != direct:
            wrong, worst = wrong + 1, max(worst, abs(today - direct))
    return done, wrong, worst


CASES = [(160_000_000, 32_768), (160_000_000, 48_000_000), (160_000_000, 120_000_000), (160_000_000, 48_000_001),
         (160_000_000, 999_999_937), (120_000_000, 48_000_000), (120_000_000, 32_768), (48_000_000, 120_000_000),
         (110_000_000, 48_000_001), (120_000_000, 999_999_937), (47_999_987, 160_000_007)]
for core, b in CASES:
    done, wrong, worst = compare(core, b, tries=40_000)
    print(f"{core:>11} {b:>11} Hz, lcm {'<=' if lcm(core, b) <= T else '> '} 10^12: {done} cycles, {wrong} differ by {worst}")
for name, rates in (("the core at 160 MHz", [160_000_000]), ("any core, lcm <= 10^12", None)):
    rng, done, wrong = random.Random(2), 0, 0
    while done < 200_000:
        if rates:
            core, b = rates[0], rng.randrange(1, 10**9)
        else:
            core, b = (rng.choice([2, 5, 10, 20, 25, 50, 125]) * 10**rng.randrange(3, 7) * rng.randrange(1, 9) for _ in "ab")
            if lcm(core, b) > T:
                continue
        got = compare(core, b, tries=40, rng=rng)
        done, wrong = done + got[0], wrong + got[1]
    print(f"{name}, random clocks from one anchor: {done} cycles, {wrong} differ")
