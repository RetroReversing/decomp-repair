"""Generators for register_reuse_repairs (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

TYPES = ["s32", "s32", "u32", "int", "signed int", "unsigned int", "s16", "u8", "unsigned char"]


def variants(rng):
    a, b, c = rng.sample(["a", "b", "c", "n", "k", "tmp", "acc"], 3)
    ty = rng.choice(TYPES)
    ty2 = ty if rng.random() < .85 else rng.choice(TYPES)
    body = [f"{ty} {a};"]
    if rng.random() < .9:
        body.append(f"{ty2} {b}{rng.choice([' = 0x10', ' = 5', '', ' = 2u'])};")
    if rng.random() < .6:
        body.append(f"{ty} {c}{rng.choice(['', ' = 7'])};")
    if rng.random() < .1:
        body.append(f"s32 *{a};" if rng.random() < .5 else f"{ty} y = &{c};")
    gen = []
    pick = rng.random()
    if pick < .35:  # copy reuse
        gen.append(f"{a} = {b};")
        for _ in range(rng.randint(1, 3)):
            gen.append(rng.choice([f"x = {c} + {a};", f"y = {a} * 3;", f"f({a});", f"{b} = 4;", f"{a}++;", f"x = {a};", f"z = {a} << 2;",
                                   "while (q) { w = 1; }", "}", "{", "lab: x = 1;", f"{c} = {a};", f"--{b};"]))
    elif pick < .6:  # early read of an unset constant
        gen.append(f"x = {a} + 1;")
        gen.append(f"y = {a} - 2;")
        if rng.random() < .5:
            gen.append(rng.choice([f"{a} = 3;", f"{b} += 1;", f"{a}++;"]))
        gen.append(f"z = {a};")
    else:  # loops and final shifts
        pre = rng.choice(["for (i = 0; i < n; i++) {", "while (n) {", "do {", "{", "if (q) {"])
        gen.append(f"{a} = {rng.choice(['0', 'x'])};")
        gen.append(pre)
        gen.append(f"    {a} = 0;")
        gen.append(f"    r = f({a});")
        gen.append("    s = " + rng.choice([f"{a} << 3", f"{a} << 31", f"{a} << 32", f"({a}) << 1", f"{a} * 4", f"{a} * 2 + 1", f"{a} * 3", f"{a} << 2 + 1", f"{a} << 1 .5", f"{a};"]) + ";")
        gen.append("}" if not pre.startswith("do") else "} while (n);")
        if rng.random() < .3:
            gen.append(f"t = {a};")
    body += gen
    if rng.random() < .05:
        body.append(rng.choice(["volatile int q;", "asm(\"nop\");", "goto out;"]))
    if rng.random() < .05:
        body.append(common.c_text(rng, 5))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name]


FUNCTIONS = {"register_reuse_repairs.variants": variants}
