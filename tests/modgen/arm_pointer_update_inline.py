"""Generators for arm_pointer_update_inline (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def arm(rng, p, v):
    k = rng.choice(["0x1F40", "5", "1.5f", "step", "-3", "p", "0x10U"])
    op = rng.choice(["+", "-", "|", "&", "^"])
    e = rng.choice([f"(i * 4) + table", "table + i", "i++ + t", "i ? a : b", f"{p} + 1", "arr[i]", "(a) + (b)"])
    sp = rng.choice(["", " "])
    form = rng.choice([0, 1, 2, 3])
    lines = [f"    {p} = {e};"]
    if form == 0:
        lines.append(f"    *{p} {op}= {k};")
    elif form == 1:
        lines.append(f"    *{p} = *{p} {op} {k};")
    elif form == 2:
        lines.append(f"    {v} = *{p}{sp}{op}{sp}{k};")
        lines.append(f"    *{p} = {v};")
    else:
        lines.append(f"    {v} = *{p} {op} {k};")
        lines.append(f"    *{p} = {rng.choice([v, v, 'other'])};")
    return lines


def variants(rng):
    p = rng.choice(["p", "ptr"])
    v = rng.choice(["v", "tmp"])
    kind = rng.choice(["s32", "s32", "u16", "unsigned int", "const s32", "struct S"])
    body = []
    if rng.random() < .93:
        body.append(f"    {kind} *{p};")
    if rng.random() < .9:
        body.append(f"    {rng.choice([kind, kind, 's16'])} {v};")
    for _ in range(rng.randint(1, 3)):
        if rng.random() < .4:
            body.append("    if (c) {")
        body += arm(rng, p, v)
        if rng.random() < .4:
            body.append("    }")
    if rng.random() < .1:
        body.append(f"    r = *{p};")
    if rng.random() < .08:
        body.append(common.c_text(rng, 5))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n".join(body)), name]


FUNCTIONS = {"arm_pointer_update_inline.variants": variants}
