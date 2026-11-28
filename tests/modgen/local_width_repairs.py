"""Generators for local_width_repairs: scalar locals that the body casts to a narrow type."""
import random

from . import common

TYPES = ["s32", "u32", "int", "unsigned int", "s32", "u32", "char", "s16"]
CASTS = ["(s8)", "(u8)", "(char)", "(signed char)", "(unsigned char)", "(s16)", "(u16)", "(short)", "(unsigned short)", "( u8 )", "(s32)", "(int)"]


def body(rng, names):
    out = []
    for _ in range(rng.randint(1, 6)):
        n = rng.choice(names)
        r = rng.random()
        if r < .35:
            out.append(f"    *p = {rng.choice(CASTS)}{n};")
        elif r < .5:
            out.append(f"    {n} = arg0 + {rng.randint(0, 9)};")
        elif r < .6:
            out.append(f"    g({rng.choice(['&', ''])}{n});")
        elif r < .7:
            out.append(f"    {{ {rng.choice(TYPES)} {n}; {n} = 1; }}")
        elif r < .8:
            out.append(f"    {rng.choice(TYPES)} {n} = 3;")
        elif r < .9:
            out.append(f"    {rng.choice(['#if 1', '// c', '/* x */', 'volatile int q;'])}")
        else:
            out.append("    " + common.c_text(rng, 4))
    return out


def source(rng):
    names = rng.sample(["a", "b", "var_a1", "temp_v0", "i", "n"], rng.randint(1, 3))
    lines = ["void f(s32 arg0, u8 *p) {"]
    for n in names:
        if rng.random() < .9:
            lines.append(f"    {rng.choice(TYPES)} {n};")
    lines += body(rng, names)
    lines.append("}")
    pre = rng.choice(["", "", "extern int g();\n", "int x;\n"])
    post = rng.choice(["", "\nvoid h(void) {}\n"])
    return pre + "\n".join(lines) + post


def variants(rng):
    s = source(rng)
    if rng.random() < .05:
        s = "volatile int v;\n" + s
    return [s, rng.choice(["f"] * 9 + ["h", "zz"])]


FUNCTIONS = {"local_width_repairs.variants": variants}
