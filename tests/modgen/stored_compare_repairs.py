"""Generators for stored_compare_repairs (tests/module_diff.py): `t = expr; *(T *) (p + K) = t; if (... t ...)` in m2c layout."""
from . import wave90a_shapes as w

TEMPS = ["t", "temp_v0", "var_s0", "sum"]
CONDS = ["({t} < x)", "(a < x && {t} < x)", "((a < x && {t} < x) || (x < a && x < {t}))", "({t} == 0)", "(x < {t})", "(a < x && {t}x < x)",
         "(*(u32 *) (q + 4) < {t})", "(other.{t} == 1)", "({t}[0] != 0)"]
STORES = ["*(u32 *) (p + 0x2E) = {t};", "*(s16 *) (p + 4) = {t};", "*(u32 *) ({t} + 8) = {t};", "*(u32 *) p = {t};", "*p = {t};", "*(u32 *) (p + 0x2E) = {u};"]
SETS = ["{t} = a + f();", "{t} = 0;", "{t} = *(u32 *) (q + 8);", "{t}={t}+1;", "{t} = ;", "{t} = a < b", "{t} = x;"]


def args(rng):
    name = w.pick_name(rng)
    t = rng.choice(TEMPS)
    u = rng.choice(TEMPS)
    block = [rng.choice(SETS).format(t=t), rng.choice(STORES[:4] * 3 + STORES).format(t=t, u=u), "if " + rng.choice(CONDS).format(t=t)]
    if rng.random() < .15:
        block[2] = rng.choice(["while ", "if", "else if ", "if  "]) + rng.choice(CONDS).format(t=t)
    stmts = ["{", "}"] if rng.random() < .0 else []
    pieces = [block[0], block[1], block[2], "{", "    x = 1;", "}"]
    if rng.random() < .15:
        pieces.insert(1, "n++;")
    out = []
    for _ in range(rng.choice((0, 0, 1))):
        out.append(w.noise(rng))
    out += pieces
    if rng.random() < .3:
        out += [block[0].replace(t, u), block[1].replace(t, u), "if " + rng.choice(CONDS).format(t=u), "{", "}"]
    src = w.func(rng, name, [f"s32 {t};", f"s32 {u};", "s32 x;"], out)
    return [src, w.target(rng, name)]


FUNCTIONS = {"stored_compare_repairs.variants": args}
