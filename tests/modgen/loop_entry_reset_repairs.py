"""Generators for loop_entry_reset_repairs (tests/module_diff.py): a counter reset after a first loop, a later loop."""
from . import common
from .wave3_m_common import func


def variants(rng):
    c = rng.choice(["i", "j", "n"])
    inc = rng.choice([f"{c} += 1;", f"{c} = {c} + 1;", f"{c} += 2;", "k += 1;"])
    body = []
    if rng.random() < .85:
        body += ["    if (n > 0)", "    {", "        do", "        {", f"            {c} += 1;", f"        }}", f"        while ({c} < n);"]
        if rng.random() < .85:
            body += [f"        {c} = 0;"]
        body += ["    }"]
    if rng.random() < .3:
        body.append("    " + common.c_text(rng, 3))
    for init in rng.sample(["o = 0;", "p = q;", "r = 0x10;", "t = -3;", f"{c} = 5;", "u = v + 1;", f"{c} == 1;"], rng.randint(0, 3)):
        body.append("    " + init)
    body += ["    do", "    {", "        x = 1;", f"        {inc}", f"    }}", f"    while ({rng.choice([c, 'z'])} < 0x20);"]
    body.append("    " + common.c_text(rng, 3))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"loop_entry_reset_repairs.variants": variants}
