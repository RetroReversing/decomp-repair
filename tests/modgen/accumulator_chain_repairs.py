"""Generators for accumulator_chain_repairs (tests/module_diff.py): `t = (*p >> 7); acc = t * X;` followed by `acc = (acc >> 7) * Y;`."""
from . import wave90a_shapes as w

LOADS = ["*(s32 *) (p + 0x10)", "*p", "(*q)", "*(s16 *) (p + 4)", "p[1]", "(a + 1)", "*(s32 *) p"]
MIDS = ["x = *(s32 *) (p + 0x14);", "y = *(s32 *) (p + 0x18);", "n++;", "m = f(x);", "z = (s32) w;", "g = (u8) h + (f32) k;",
        "t = 1;", "acc = 0;", "a2 = {t} + 1;", "x = func_80001000(1);"]


def args(rng):
    name = w.pick_name(rng)
    t, acc = rng.choice(["t", "temp_v0", "tt"]), rng.choice(["acc", "var_s0", "t2"])
    n = rng.choice(["7", "7", "8", "15"])
    first = f"{t} = ({rng.choice(LOADS)} >> {n});"
    prod = f"{acc} = {t} * {rng.choice(['0x1F', '3', 'k + 1', 'f(2)'])};"
    follow_n = n if rng.random() < .85 else "9"
    follow_acc = acc if rng.random() < .9 else "other"
    follow = f"{follow_acc} = ({acc} >> {follow_n}) * {rng.choice(['5', 'Y'])};"
    mids = [rng.choice(MIDS).format(t=t) for _ in range(rng.choice((0, 0, 1, 2, 3, 5)))]
    stmts = [first] + mids + [prod, follow]
    if rng.random() < .2:
        stmts.insert(rng.randint(0, len(stmts)), w.noise(rng))
    ind = "    "
    src = w.func(rng, name, [f"s32 {t};", f"s32 {acc};"], stmts)
    if rng.random() < .1:
        src = src.replace(ind + first, ind + first + "  ", 1)
    return [src, w.target(rng, name)]


FUNCTIONS = {"accumulator_chain_repairs.variants": args}
