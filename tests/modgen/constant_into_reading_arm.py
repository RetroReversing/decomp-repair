"""Generators for constant_into_reading_arm (tests/module_diff.py): `V = K;` before an `if`, one side reading V."""
from . import common
from .wave3_m_common import func


def variants(rng):
    v = rng.choice(["flag", "one", "q"])
    body = [rng.choice([f"    s32 {v};", f"    u8 {v};", f"    unsigned int {v};", "    s32 other;"]) if rng.random() < .85 else "    " + common.c_text(rng, 2)]
    body.append("    " + rng.choice([f"{v} = 1;", f"{v} = 0x10;", f"{v} = -1;", f"{v} = 3u;", f"{v} = x;", f"{v} = 1.5;"]))
    cond = rng.choice(["if (c)", "if (c == 1)", f"if ({v})", "if (f(x))"])
    use = rng.choice([f"total += {v};", f"y = {v} ^ 1;", "y = 2;", f"p = &{v};", f"p = &{v}.x;"])
    uses_in = lambda: ["        " + use] + (["        " + common.c_text(rng, 2)] if rng.random() < .3 else [])
    shape = rng.random()
    if shape < .35:
        body += [f"    {cond}", "    {"] + uses_in() + ["    }", "    else", "    {", "        y = 3;", "    }"]
    elif shape < .5:
        body += [f"    {cond} {{", "        y = 3;", "    } else {"] + uses_in() + ["    }"]
    elif shape < .8:
        leave = rng.choice(["return 0;", "return;", "goto out;", "goto L2;", "x = 1;"])
        body += [f"    {cond}", "    {", "        y = 3;", f"        {leave}", "    }", "    " + use, "    " + common.c_text(rng, 2)]
        if rng.random() < .6:
            body += ["    out:", "    " + rng.choice([f"z = {v};", "z = 1;"])]
    else:
        body += [f"    {cond}", "    {", "        y = 3;", "    }", "    else", "    {", "        y = 4;", "    }", "    " + use]
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"constant_into_reading_arm.variants": variants}
