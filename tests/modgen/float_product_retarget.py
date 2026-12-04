"""Generators for float_product_retarget (tests/module_diff.py): float locals and a call product in a do loop."""
from . import common
from .wave3_m_common import func


def variants(rng):
    fl = rng.sample(["d", "e", "g", "h"], rng.randint(1, 4))
    body = [f"    {rng.choice(['f32', 'float'])} {n};" for n in fl]
    d = fl[0]
    other = rng.choice(fl)

    def loop(first, mid):
        out = ["    do", "    {", f"        {first}"]
        out += ["        " + m for m in mid]
        out += ["    }", "    while (i < 4);"]
        return out
    for _ in range(rng.randint(1, 2)):
        stmt = rng.choice([f"{d} = f(a) * {d};", f"{d} = g(1);", f"{d} = {d} * 2;", f"{d} = h({d}) * 3;", f"{d} = f(a) + {d};"])
        first = f"{d} = {rng.choice(['0', 'k', d + ' + 1'])};" if rng.random() < .35 else stmt
        mid = [stmt] if first != stmt else []
        for _ in range(rng.randint(0, 3)):
            mid.append(rng.choice([f"x = {d};", f"{other} = {d};", f"{d} += 1;", common.c_text(rng, 3), f"{other} = 1;", "if (x)", "{", "}"]))
        body += loop(first, mid)
        if rng.random() < .4:
            body.append("    " + rng.choice([f"{other} = 2;", f"y = {other};", f"{d} = 0;", f"z = {d};"]))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"float_product_retarget.variants": variants}
