"""Generators for loop_index_cast_strip (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

CASTS = ["(unsigned short)", "(u8)", "(s16)", "( char )", "(unsigned char)", "(signed char)", "(int)", "(short)"]


def subscript(rng, i):
    a, b = rng.choice(CASTS), rng.choice(CASTS)
    form = rng.choice([f"{a} {i}"] * 3 + [f"{a} ({b} {i})"] * 3 + [f"{a} {b} {i}", f"{a} (({b}) {i})", f"{a} ({b} {i}))", f"{i}", f"{a} ({i}", f"{a} {i} )"])
    return f"a[{form}]"


def loop(rng):
    i = rng.choice(["i", "j", "idx"])
    n = rng.choice(["8", "16", "128", "129", "0x40", "0x100", "5u", "200", "010", "0", "8", "8", "16", "0x7F"])
    step = rng.choice([f"{i}++", f"++{i}", f"{i} += 1", f"{i}+=1", f"{i}++", f"{i}++", f"{i} += 2"])
    start = rng.choice(["0"] * 8 + ["1"])
    body = [f"b[{i}] = {subscript(rng, i)};" for _ in range(rng.randint(0, 3))]
    if rng.random() < .08:
        body.append(rng.choice([f"{i}++;", f"{i} = 3;", f"f(&{i});", f"{i} <<= 1;", f"if ({i} == 2) x = 1;", common.c_text(rng, 3)]))
    return f"for ({i} = {start}; {i} < {n}; {step}) {{\n        " + "\n        ".join(body) + "\n    }"


def variants(rng):
    body = [loop(rng) for _ in range(rng.randint(0, 3))]
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name]


FUNCTIONS = {"loop_index_cast_strip.variants": variants}
