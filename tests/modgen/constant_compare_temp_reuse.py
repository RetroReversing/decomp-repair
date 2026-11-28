"""Generators for constant_compare_temp_reuse (tests/module_diff.py): a memory test, stores through a base, then `x = ... + 0x8000;`."""
from . import common

TESTS = ["D->f != 4", "*(s32 *) (D + 0x7C) == 4", "p->state >= 2", "*(u8 *) (q + 0x10) < 3", "a != 4", "foo(a) == 1", "(*x) > -5",
         "sizeof(D) == 4", "D->f = 4", "*(u16 *) (b + 8) != 0", "arr[1] > 2", "(*(s32 *) (p + 4)) <= 7"]
CONSTS = ["0x8000", "0x8000", "0x12345", "32768", "0x7FFF", "0x10000u", "100000", "0X9000U", "5"]
STORES = ["*(s32 *) (p + 4) = 0;", "*(u16 *) (p + 8) = a;", "*(s32 *) (q + 4) = 1;", "*(volatile s32 *) (p + 12) = 2;", "*(u8 **) (p + 0x10) = 0;",
          "x = 3;", "*(s32 *) (p + 4) == 5;"]
LOADS = ["*(s32 *) (p + 0x14)", "*(u16 *) (p + 8)", "p->y", "*(u8 **) (p + 4)", "*(s32 *) (q + 0x14)", "v"]


def source(rng):
    ind = rng.choice(["    ", "\t"])
    out = ["s32 f(s32 a) {"]
    if rng.random() < .8:
        out.append(f"{ind}s32 {rng.choice(['k', 'kv', 'x'])};")
    for _ in range(rng.randint(1, 3)):
        n = rng.random()
        if n < .6:
            out.append(f"{ind}if ({rng.choice(TESTS)}) {{ return 0; }}" if rng.random() < .5 else f"{ind}if ({rng.choice(TESTS)})\n{ind}{ind}return 0;")
        if n > .3:
            for _ in range(rng.randint(0, 3)):
                out.append(ind + rng.choice(STORES))
            lhs = rng.choice(["obj->x", "*(s32 *) (o + 8)", "x", "y"])
            out.append(f"{ind}{lhs} = {rng.choice(LOADS)} + {rng.choice(CONSTS) if rng.random() < .985 else "040000"};")
        if rng.random() < .15:
            out.append(ind + common.c_text(rng, 4))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"constant_compare_temp_reuse.variants": variants}
