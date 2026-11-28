"""Generators for combined_store_repairs (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    bits, base, half = rng.choice([("bits", "base", "half"), ("temp_a", "temp_b", "temp_c"), ("v0", "v1", "v2")])
    if rng.random() < .05:
        half = bits
    sh = rng.choice(["31", "0x1f", "0x1F", "30"])
    sp = lambda: rng.choice([" ", "", "  "])
    prod = rng.choice(["a * b", "*p * 4", "(s32) *q * x"] * 4 + ["f(a) * 2", "a + b", "x++ * y", "a * volatile_b"])
    load = rng.choice(["*arr * 2", "(s32) *ptr * 4", "*(s32 *) (w * 4)"] * 3 + ["p[2] * 3", "base_val + z"])
    dst = rng.choice(["*out * 4", "*dst * 2", "*o * y"] * 3 + ["(*o).x * y", "*dst", "out->x * 2", "d"])
    cast = rng.choice(["(s32) ", "", "(s32)"])
    lines = [
        f"    {bits} = {prod};",
        f"    {base} = {load};",
        f"    {half} = (s32){sp()}({sp()}{bits}{sp()}+{sp()}({sp()}{bits}{sp()}>>{sp()}{sh}{sp()}){sp()}){sp()}>>{sp()}1{sp()};",
        f"    {dst} = {cast}({sp()}{base}{sp()}+{sp()}{half}{sp()});",
    ]
    if rng.random() < .05:
        lines.insert(rng.randint(0, 4), f"    {rng.choice([base, half, bits])} = 3;")
    if rng.random() < .05:
        lines.append(f"    use({rng.choice([bits, base, half])});")
    if rng.random() < .05:
        lines.insert(2, "")
    decls = [f"    {rng.choice(['u32'] * 8 + ['s32'])} {bits};", f"    {rng.choice(['s32'] * 8 + ['u32'])} {base};", f"    {rng.choice(['s32'] * 8 + ['int'])} {half};"]
    if rng.random() < .05:
        decls.pop(rng.randrange(3))
    ops = ["a", "b", "p", "q", "x", "arr", "ptr", "z", "w", "o", "dst", "out", "y", "d", "base_val"]
    for o in ops:
        if rng.random() < .97:
            decls.append(f"    {rng.choice(['s32', 'u32', 'u8', 'void', 'char', 's32', 'u8'])} *{o};")
    body = "\n".join(decls + lines)
    if rng.random() < .1:
        body += "\n" + common.c_text(rng, 4)
    src = func(rng, body)
    if rng.random() < .05:
        src = src.replace(">>", "/")
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [src, name]


FUNCTIONS = {"combined_store_repairs.variants": variants}
