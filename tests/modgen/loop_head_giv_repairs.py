"""Generators for loop_head_giv_repairs (tests/module_diff.py): a walking pointer and a derived pointer in a do loop."""
from . import common
from .wave3_m_common import func


def variants(rng):
    body = []
    for _ in range(rng.randint(1, 2)):
        x = rng.choice(["base", "p"])
        y = rng.choice(["sp", "q"])
        k = rng.choice(["0xC2", "12", "0X1f"])
        derived = f"{y} = {x} + {k};"
        body.append("    " + derived if rng.random() < .85 else "    " + common.c_text(rng, 2))
        body += ["    do", "    {"]
        body += ["        " + common.c_text(rng, 4) for _ in range(rng.randint(0, 2))]
        body.append(f"        {rng.choice([x, x, 'z'])} += {rng.choice(['0x1A0', '4'])};")
        body.append("        " + (derived if rng.random() < .85 else f"{y} = {x} + 1;"))
        body += ["    }", "    while (x < 1);"]
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"loop_head_giv_repairs.variants": variants}
