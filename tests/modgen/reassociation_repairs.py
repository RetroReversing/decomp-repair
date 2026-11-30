"""Generators for reassociation_repairs (tests/module_diff.py): typed functions with chains of three to five operands of
`+ * | & ^` (unsigned, signed with small ranges, pointers, floats, calls, volatile names), in returns, conditions,
initialisers and assignments (including m2c's `M2C_FIELD(...) = ...` stores)."""
from .wave40_a_common import HEADERS, function

POOL = ["a", "b", "c", "d", "x", "(a & 7)", "(b & 255)", "(c & 15)", "(a << 12)", "(b << 11)", "(d << 4)", "7", "0x300", "(u16)a", "(s16)b", "(x >> 2)",
        "id", "p", "q", "f()", "g_val", "hw", "1.5f", "65535", "-4", "(c - d)", "(a % 5)", "rows[id].n"]


def chain(rng):
    op = rng.choice(["+", "+", "*", "|", "&", "^", "+", "-"])
    ty = rng.random()
    pool = POOL if ty < .3 else POOL[:5] + POOL[5:12]
    parts = [rng.choice(pool) for _ in range(rng.choice([2, 3, 3, 3, 4, 4, 5, 6]))]
    text = parts[0]
    for part in parts[1:]:
        text = f"({text} {op} {part})" if rng.random() < .15 else f"{text} {op} {part}"
    return text


def stmt(rng):
    e, r = chain(rng), rng.random()
    if r < .3:
        return f"return {e};"
    if r < .5:
        return f"x = {e};"
    if r < .6:
        return f"if (({e}) != 0) {{ x = 1; }}"
    if r < .7:
        return f"u32 t9 = {e};"
    if r < .8:
        return f"M2C_FIELD(p, s32 **, 4) = {e};"
    if r < .9:
        return f"foo({e}, {chain(rng)});"
    return f"p[0] = x == {e};"


def args(rng):
    src = function(rng, [stmt(rng) for _ in range(rng.randint(1, 3))])
    if rng.random() < .7:  # the uniform unsigned case, where every grouping is exact
        src = src.replace("s32 a", "u32 a").replace("s16 a", "u32 a").replace("f32 a", "u32 a")
        for v in "bcdx":
            src = src.replace(f"s32 {v}", f"u32 {v}").replace(f"f32 {v}", f"u32 {v}").replace(f"s16 {v}", f"u32 {v}")
    if "u32 a" in src and rng.random() < .8:
        src = src.replace("u16 a", "u32 a").replace("u16 b", "u32 b").replace("u16 c", "u32 c").replace("u16 d", "u32 d")
    out = [src, "func" if rng.random() < .95 else "other", rng.choice(HEADERS)]
    if rng.random() < .15:
        out.append(rng.choice([32, 16, 64, None]))
    return out


FUNCTIONS = {"reassociation_repairs.variants": args}
