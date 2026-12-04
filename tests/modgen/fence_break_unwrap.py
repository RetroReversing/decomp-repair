"""Generators for fence_break_unwrap (tests/module_diff.py): `do { } while (0);` fences, some holding a break."""
from . import common
from .wave3_m_common import func


def fence(rng, depth, ind):
    out = [f"{ind}do", f"{ind}{{"]
    for _ in range(rng.randint(0, 3)):
        r = rng.random()
        if depth < 3 and r < .3:
            out += fence(rng, depth + 1, ind + "  ")
        elif r < .45:
            out += [f"{ind}  switch (x)", f"{ind}  {{", f"{ind}    break;", f"{ind}  }}"]
        elif r < .55:
            out += [f"{ind}  while (x)", f"{ind}  {{", f"{ind}    break;", f"{ind}  }}"]
        elif r < .8:
            out.append(f"{ind}  break;")
        else:
            out.append(f"{ind}  " + rng.choice(["x = 1;", "f(x);", common.c_text(rng, 3)]))
    out += [f"{ind}}}", f"{ind}while ({rng.choice(['0'] * 7 + ['x', ' 0 '])});"]
    return out


def variants(rng):
    body = []
    for _ in range(rng.randint(1, 4)):
        body += fence(rng, 0, "    ")
        if rng.random() < .3:
            body.append("    " + common.c_text(rng, 3))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"fence_break_unwrap.variants": variants}
