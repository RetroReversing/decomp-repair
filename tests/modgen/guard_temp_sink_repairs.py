"""Generators for guard_temp_sink_repairs (tests/module_diff.py): `t = e;` before an `if` that alone uses it."""
from . import common
from .wave3_m_common import func


def variants(rng):
    t = rng.choice(["t", "temp_v1", "x"])
    body = []
    if rng.random() < .5:
        body.append(f"    s32 {t};")
    if rng.random() < .4:
        body.append("    s32 other;")
    e = rng.choice(["x - 0x2000", "a + b", "f(a)", "other * 2", "a;", "0"])
    setter = f"{t} = {e};" if not e.endswith(";") else f"{t} = a;"
    mode = rng.random()
    body.append("    " + (f"do {{ {setter} }} while (0);" if mode < .2 else setter))
    if rng.random() < .3:
        body.append("")
    test = rng.choice(["if (x != 0x2000)", "if (y)", f"if ({t} > 1)", "if (g(x))", "if (x)"])
    if rng.random() < .5:
        body += ["    " + test, "    {"]
    else:
        body.append("    " + test + " {")
    inner = []
    if rng.random() < .4:
        inner.append("        " + rng.choice(["s32 k;", "s32 other = a;", "u32 m = 3;", "s32 z = x;", "int n;", "f32 w = 1;"]))
    inner.append(f"        {rng.choice(['y', 'z'])} = {t} + 1;" if rng.random() < .85 else "        " + common.c_text(rng, 3))
    body += inner + ["    }"]
    if rng.random() < .3:
        body.append(f"    {rng.choice(['y', t])} = 2;")
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"guard_temp_sink_repairs.variants": variants}
