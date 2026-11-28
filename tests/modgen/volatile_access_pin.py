"""Generators for volatile_access_pin (tests/module_diff.py): straight runs of `*((T *) (((char *) base) + off))` accesses."""
from . import common

TYPES = ["s16", "u8", "f32", "s32", "unsigned int", "u16"]
BASES = ["p", "p", "q", "state"]


def access(rng, base=None, off=None):
    base = base or rng.choice(BASES)
    off = off if off is not None else rng.choice([4, 8, 0x10, 0x14, "0x20", 12, "012" if rng.random() < .03 else 16, "00"])
    if isinstance(off, int) and rng.random() < .5:
        off = hex(off)
    t = rng.choice(TYPES)
    ch = rng.choice(["char", "char", "u8", "s8"])
    if rng.random() < .65:
        return f"*(({t} *) ((({ch} *) {base}) + {off}))"
    return f"*({t} *) (({ch} *) {base} + {off})"


def statement(rng, base):
    r = rng.random()
    a = access(rng, base)
    if r < .3:
        return f"{a} = {rng.choice(['0', 'x', 'a + 1', '1.0f'])};"
    if r < .5:
        return f"x = {a};"
    if r < .6:
        return f"{a} {rng.choice(['|=', '+=', '<<=', '=='])} 2;"
    if r < .67:
        return f"y = {a} + {access(rng, base)};"
    if r < .72:
        return f"foo({a});"
    if r < .77:
        return f"{a}++;"
    if r < .8:
        return f"volatile int v = {a};" if rng.random() < .5 else f"{a} = *(volatile s32 *)((char *) {base} + 4);"
    if r < .87:
        return rng.choice(["a = b;", "x = 1;", "z = a * 3;", "if (a) { b = 1; }", "return;", "while (a) { a--; }", "case 3:"])
    return f"x = {access(rng, rng.choice(BASES))};"


def source(rng):
    base = rng.choice(BASES)
    ind = rng.choice(["    ", "\t"])
    out = ["void f(s32 a) {"]
    for _ in range(rng.randint(2, 7)):
        out.append(ind + statement(rng, base if rng.random() < .8 else None) if rng.random() < .9 else ind + common.c_text(rng, 4))
        if rng.random() < .1:
            out.append("")
        if rng.random() < .05:
            out.append(rng.choice(["#if 1", "/* c */", "  \"s\";"]))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"volatile_access_pin.variants": variants}
