"""Generators for clamp_default_scope_repairs (tests/module_diff.py): m2c clamps and near misses."""
from . import common
from .wave3_m_common import func

VARS = ["v", "temp_a0", "x", "y"]


def clamp(rng, ind):
    v = rng.choice(VARS)
    num = rng.choice(["0", "0x7F0000", "12", "0XaB", "-1", "1.5"])
    out = [f"{ind}{v} = {num};"]
    if rng.random() < .85:
        out.append(f"{ind}if (x >= 0)" if rng.random() < .8 else f"{ind}{rng.choice(['while (x)', 'else'])}")
    if rng.random() < .85:
        out.append(f"{ind}{{")
        inner = [f"{ind}  {rng.choice([v, rng.choice(VARS)])} = {rng.choice(['x', '0', 'y + 1'])};" if rng.random() < .8 else f"{ind}  " + common.c_text(rng, 3)]
        out += inner + [f"{ind}}}"]
        if rng.random() < .4:
            out += [f"{ind}else", f"{ind}{{", f"{ind}  {v} = 0;", f"{ind}}}"]
    return out


def variants(rng):
    body = []
    for _ in range(rng.randint(1, 3)):
        body += clamp(rng, "    ")
        if rng.random() < .4:
            body.append("    " + common.c_text(rng, 4))
    if rng.random() < .5:
        body = ["    s32 v;"] + body
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"clamp_default_scope_repairs.variants": variants}
