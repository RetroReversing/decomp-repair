"""Generators for guarded_masked_counter_for (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def variants(rng):
    wide, narrow = rng.choice([("var_s0", "var_a0"), ("w", "n")]) if rng.random() < .95 else ("v", "v")
    mask = rng.choice(["0xFFFF", "0xffff", "65535", "0xFF", "255", "0xFFFF", "0xFF", "0x1FF"])
    local = rng.choice(["start", "s"])
    bound_e = rng.choice(["((page - 1) * 6) + 6", f"({local} + 6)", f"{local} + 6", "10", "limit"])
    guard_e = bound_e if rng.random() < .8 else rng.choice([f"({local} + 6)", "(page - 1) * 6 + 6", "limit", "x"])
    use_local = rng.random() < .7
    start_e = local if use_local else rng.choice(["(page - 1) * 6", "0", "k"])
    ind = rng.choice(["    ", "    ", "        "])
    lines = []
    decls = rng.sample(["s32 " + wide + ";", "u32 " + narrow + ";", "s32 " + local + ";", "int " + narrow + ";", "s32 temp_v0;", "s32 copy;"], rng.randint(0, 5))
    lines += [ind + d for d in decls]
    if use_local:
        lines.append(f"{ind}{local} = (page - 1) * 6;")
    lines.append(f"{ind}{wide} = {start_e};")
    lines.append(f"{ind}{narrow} = {wide} & {mask};")
    lines.append(f"{ind}if ({narrow} < {guard_e}) {{")
    lines.append(f"{ind}do {{")
    inner = []
    for _ in range(rng.randint(0, 3)):
        inner.append(rng.choice([f"{narrow}", f"{wide} & {mask}", f"table[{narrow}]", f"({wide} & {mask})"]).join(["x = ", ";"]))
    if rng.random() < .4:
        inner.append(f"temp_v0 = {narrow};")
        inner.append("y = temp_v0 + 1;")
    if rng.random() < .15:
        inner.append("continue;")
    inner.append(rng.choice([f"{wide} += 1;", f"{wide}++;", f"++{wide};", f"{wide} += 2;"]))
    if rng.random() < .5:
        inner.append("f(x);")
    elif rng.random() < .1:
        inner.append(f"g({narrow});")
    inner.append(f"{narrow} = {wide} & {mask};")
    lines += [f"{ind}    {s}" for s in inner]
    lines.append(f"{ind}}} while ({narrow} < {bound_e});")
    lines.append(f"{ind}}}")
    if rng.random() < .8:
        lines.append(rng.choice([f"{ind}return;", f"{ind}z = {wide};", f"{ind}z = {narrow};", f"{ind}f({local});"]))
    if rng.random() < .05:
        lines.append(common.c_text(rng, 2))
    src = func(rng, "\n".join(lines))
    return [src, "func_80001234" if rng.random() < .96 else "x"]


FUNCTIONS = {"guarded_masked_counter_for.variants": variants}
