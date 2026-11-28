"""Generators for measured_case_float_sign (tests/module_diff.py): switch arms assigning float literals, rows that swap a
sign-bit pair, with random mutations."""
import struct

LITS = ["1.5f", "-1.5f", "2.0f", "-2.0f", "0.25f", ".5f", "-.5f", "3.f", "1e2f", "-1e2f", "2.5E1F", "1.5F", "-0.0f", "0.0f", "1e99f", "-1e99f"]


def bits(lit):
    return struct.unpack(">I", struct.pack(">f", float(lit[:-1])))[0]


def rows_for(a, b, rng):
    ba, bb = bits(a), bits(b)
    rows = []
    for x, y in ((ba, bb), (bb, ba)):
        reg = rng.choice(["$at", "$at", "$t0"])
        rows.append(("i", f"lui {reg}, 0x{x >> 16:x}", f"lui {reg}, 0x{y >> 16:x}"))
        rows.append((" ", f"ori {reg}, {reg}, 0x{x & 0xffff:x}", f"ori {reg}, {reg}, 0x{x & 0xffff:x}"))
        rows.append((" ", f"mtc1 {reg}, $f0", f"mtc1 {reg}, $f0"))
    return rows


def variants(rng):
    base = rng.choice(["1.5f", "2.0f", "0.25f", ".5f", "1e2f", "2.5E1F", "-1.5f", "3.f", "1.5F"])
    pos = base[1:] if base.startswith("-") else base
    neg = "-" + pos
    pair = (pos, neg) if rng.random() < .5 else (neg, pos)
    rows = rows_for(pair[0], pair[1], rng)
    var = rng.choice(["step", "x"])
    arms = [f"    case 1: {var} = {pair[0]}; break;", f"    case 2: {var} = {pair[1]}; break;"]
    r = rng.random()
    if r < .07:
        arms.append(f"    case 3: {var} = {pair[0]}; break;")
    elif r < .12:
        arms[1] = arms[1].replace(var, "y")
    elif r < .16:
        arms.insert(1, f"    case 5: {{ {var} = 4.0f; }} break;")
    elif r < .2:
        arms.insert(1, "    case 5: if (a) {")
    elif r < .24:
        arms[0] = arms[0].replace("case 1", "case 0x1")
    elif r < .27:
        arms.append(f"    case 4: {var} = {rng.choice(LITS)}; break;")
    src = f"extern float {var};\nvoid f(int kind) {{\n    switch (kind) {{\n" + "\n".join(arms) + "\n    }\n}\n"
    if rng.random() < .1:
        src = src.replace("switch (kind) {", "switch (kind) { /* c */", 1)
    if rng.random() < .05:
        src = src.replace("switch (kind)", "switch (kind) x")
    q = rng.random()
    if q < .05:
        rows = rows[:3]
    elif q < .1:
        rows[5] = ("r", rows[5][1], "mtc1 $at, $f2")
    elif q < .14:
        rows[0] = ("r",) + rows[0][1:]
    elif q < .17:
        rows[3] = ("i", "lui $at, 0x3fc1", rows[3][2])
    elif q < .2:
        rows = rows + rows[:3]
    return [src, rng.choice(["f"] * 20 + ["g"]), rows]


FUNCTIONS = {"measured_case_float_sign.variants": variants}
