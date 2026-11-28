"""Generators for loop_shape_repairs (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def poll(rng):
    ind = rng.choice(["    ", "", "\t"])
    body = "".join(f"{ind}    {rng.choice(['var_s0', 'x', 'i'])} = {rng.choice(['0', '-1', '0x10', '5U'])};{rng.choice(['', ' '])}\n"
                   for _ in range(rng.randint(1, 3)))
    cond = rng.choice(["osRecvMesg(&D, 0, 0) == 0", "f(g(x)) != 0", "a(", "b)", "x"])
    return f"{ind}do {{\n{body}{ind}}} while ({cond});\n"


def conversion(rng):
    ind = rng.choice(["    ", ""])
    x, v, sym = rng.choice(["arg0", "x"]), rng.choice(["temp_v0", "v"]), rng.choice(["D_80001000", "sym"])
    first = f"{sym} <= {x}" if rng.random() < .5 else f"{x} >= {sym}"
    s = f"{ind}if ({first}) {{\n{ind}    {v} = (s32) ({x} - {sym}) | 0x80000000;\n{ind}}} else {{\n{ind}    {v} = (s32) {x};\n{ind}}}\n"
    if rng.random() < .6:
        f = rng.choice(["ret", "f"])
        vv = v if rng.random() < .8 else "other"
        s += f"{ind}{f} = (f64) {vv};\n{ind}if ({vv} < 0) {{\n{ind}    {f} += D_80002000;\n{ind}}}\n{ind}return {f};"
    return s


def variants(rng):
    parts = [rng.choice([poll, conversion])(rng) for _ in range(rng.randint(1, 3))]
    if rng.random() < .2:
        parts.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "".join(parts)), name]


FUNCTIONS = {"loop_shape_repairs.variants": variants}
