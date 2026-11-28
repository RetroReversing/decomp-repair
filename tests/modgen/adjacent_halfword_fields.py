"""Generators for adjacent_halfword_fields (tests/module_diff.py): `(s16) M2C_FIELD(p, s32 *, off)` beside `M2C_FIELD(p, s16 *, off)`."""
from . import common

NAMES = ["func_80001000", "step", "f"]


def off(rng, like=None):
    if like is not None and rng.random() < .8:
        return like
    return rng.choice(["0x30", "0X30", "0x32", "48", "0x34", "0x3", "4", "0", "0x00", "00", "08", "0x30U", "48u", "0x7FFFFFFFFFFFFFFFFFFFFFFFFFFF"] if rng.random() < .15 else ["0x30", "48", "0x34", "0x0", "0x10", "12"])


def stmt(rng, shared):
    p = rng.choice(["p", "q", "this"])
    o = off(rng, shared)
    kind = rng.random()
    if kind < .4:
        return f"a = (s16) M2C_FIELD({p}, s32 *, {o}) + x;"
    if kind < .8:
        return f"b = M2C_FIELD({p}, {rng.choice(['s16', 'u16', 's16', 's32'])} *, {o}) + y;"
    return rng.choice([f"c = (s16)M2C_FIELD({p},s32 *,{o});", f"(s16) M2C_FIELD({p}, s16 *, {o});", common.c_text(rng, 3)])


def variants(rng):
    name = rng.choice(NAMES)
    shared = off(rng)
    body = [stmt(rng, shared) for _ in range(rng.randint(0, 6))]
    if rng.random() < .1:
        body.insert(0, "#define Z 1")
    src = "void %s(void) {\n  %s\n}\n" % (name, "\n  ".join(body))
    if rng.random() < .05:
        src = common.c_text(rng, 6)
    return [src, name]


FUNCTIONS = {"adjacent_halfword_fields.variants": variants}
