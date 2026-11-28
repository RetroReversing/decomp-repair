"""Generators for narrow_chains (tests/module_diff.py): a `u8` local set to `wide & 0xFF`, widened to u16 with the mask use re-spelled."""
from . import common

WIDES = ["w", "var_s0", "temp_a1"]
NARROWS = ["n", "temp_u8", "b"]


def source(rng):
    n, w = rng.choice(NARROWS), rng.choice(WIDES)
    c = rng.choice(["cp", "tmp"])
    lines = []
    ntype = rng.choice(["u8"] * 9 + ["s8", "volatile u8"])
    wtype = rng.choice(["s32", "u32", "int", "unsigned int", "unsigned  int", "s16"] if rng.random() < .2 else ["s32", "u32", "int"])
    decls = [f"{ntype} {n};", f"{wtype} {w};"]
    if rng.random() < .5:
        decls.append(f"s32 {c};")
    if rng.random() < .05:
        decls.append(f"{wtype} {w};")
    rng.shuffle(decls)
    lines += decls
    if rng.random() < .5:
        lines.append(f"{c} = {w};\n    {c} = (u16){c} & 0xFF;")
    lines.append(f"{w} = g();")
    if rng.random() < .85:
        lines.append(f"{n} = {w} & 0xFF;")
    else:
        lines.append(f"{n} = {w} & 0xFFFF;")
    after = [f"h({n});", f"y = {w} & 0xff;", f"{n}++;", f"{w} += 1;", f"p = &{w};", "z = a & b;", f"q = {w} & 0xFF;"]
    lines.append(f"h({n});")
    if rng.random() < .8:
        lines.append(f"x = {w} & 0xFF;")
    for _ in range(rng.randint(0, 2)):
        lines.append(rng.choice(after[:1] * 3 + after if rng.random() < .2 else after[:1]))
    if rng.random() < .1:
        lines.insert(rng.randint(0, 2), "#ifdef X")
    if rng.random() < .1:
        lines += [f"{n} = {w} & 0xFF;"]
    body = "\n    ".join(lines)
    return "void f(void) {\n    " + body + ("\n    " + common.c_text(rng, 2) if rng.random() < .1 else "") + "\n}\n"


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"narrow_chains.variants": variants}
