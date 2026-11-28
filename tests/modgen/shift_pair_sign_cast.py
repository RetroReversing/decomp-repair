"""Generators for shift_pair_sign_cast (tests/module_diff.py)."""
from . import common

VARS = ["D", "val", "x_1", "g"]
NUMS = ["8", "0x8", "0x10", "16", "24", "0x18", "0", "1", "31", "0x1", "010", "00", "99999999999999999999999999999999999999999"]


def pair(rng):
    x = rng.choice(VARS)
    if rng.random() < .3:
        x = "(u32) " + x
    left = rng.choice(NUMS[:4] + NUMS[:4] + NUMS)
    right = rng.choice(["24", "0x18", "16", "0x10", "8", "24", "16"] + (NUMS if rng.random() < .1 else []))
    return f"(((s32) ({x} << {left})) >> {right})"


def source(rng):
    lines = []
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(["u32 {v};", "u32 *{v};", "s32 {v};", "u32 {v}[4];", "int {v}, u32 {v};", "f({v}, u32 {v})"]).format(v=rng.choice(VARS)))
    for _ in range(rng.randint(0, 4)):
        lines.append(rng.choice(["x = {p};", "y = a + {p};", "f({p}, {p});", "{c}"]).format(p=pair(rng), c=common.c_text(rng, 3)))
    return "\n".join(lines)


def variants(rng):
    return [source(rng), None, rng.choice([None, "", source(rng) if rng.random() < .5 else "u32 D;\nu32 val;"])]


FUNCTIONS = {"shift_pair_sign_cast.variants": variants}
