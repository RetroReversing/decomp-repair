"""Generators for callee_narrow_return (tests/module_diff.py): prototypes of word-returning callees and their call sites."""
from .wave5_l_common import wrap

NAME = "func_80001234"


def make(rng):
    pre = []
    callees = ["spawn", "make", "other"][:rng.randint(1, 3)]
    for c in callees:
        pre.append(rng.choice(["s32 %s(s32 a);", "extern u32 %s(void);", "int %s(s32 a, s32 b);", "unsigned int %s(void);", "  extern  unsigned %s( );",
                               "u16 %s(void);", "s32 %s(s32 a) ;"]) % c)
    body = ["    u16 e;", "    s16 f;", "    s32 w;", "    u8 g;"]
    kind_pool = ["e", "e", "f", "g", "w"]
    for c in callees:
        for _ in range(rng.randint(0, 3)):
            r = rng.random()
            if r < .5:
                body.append("    %s = %s(%s);" % (rng.choice(kind_pool), c, rng.choice(["1", "", "arg0"])))
            elif r < .65:
                body.append("    %s(1);" % c)
            elif r < .75:
                body.append("    { %s(2); }" % c)
            elif r < .82:
                body.append("    p = &%s;" % c)
            elif r < .9:
                body.append("    if (%s(1)) { e = 1; }" % c)
            elif r < .95:
                body.append("    x.%s(1);" % c)
            else:
                body.append("    e = %s(1)\n;" % c)
    src = "\n".join(pre) + "\n" + wrap(rng, NAME, "\n".join(body))
    return [src, NAME if rng.random() < .95 else "spawn"]


FUNCTIONS = {"callee_narrow_return.variants": make}
