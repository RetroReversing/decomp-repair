"""Generators for sentinel_local_repairs: functions comparing values with `-1`, `0xFF`, `(-2)`, ... in several places."""
from . import common

LITS = ["-1", "-1", "(-1)", "- 1", "0xFF", "0xffU", "255", "-2", "(-2)", "- 0x10", "0", "1", "-1L", "100u", "0x7fffffff", "- (1)"]
STEMS = ["sentinel_neg0", "sentinel_const0", "sentinel_neg1", "sentinel_const1"]


def body(rng):
    out = []
    for _ in range(rng.randint(1, 8)):
        lit = rng.choice(LITS)
        k = rng.random()
        if k < .3:
            out.append(f"    if (x == {lit}) y = 1;")
        elif k < .5:
            out.append(f"    if ({lit} != y) y = 2;")
        elif k < .6:
            out.append(f"    if (x->f == {lit} || p.g != {lit}) z();")
        elif k < .7:
            out.append(f"    a = b == {lit}.5;")
        elif k < .75:
            out.append(f"    if ({STEMS[rng.randrange(4)]} == 1) w();")
        elif k < .8:
            out.append("    // x == -1")
        elif k < .85:
            out.append("    x = foo(" + lit + ");")
        else:
            out.append("    " + common.c_text(rng, 4))
    return "\n".join(out)


def args(rng):
    name = rng.choice(["func_80001", "func_80001", "other"])
    head = rng.choice(["void func_80001(s32 x, s32 y) {", "s32 func_80001(s32 x)\n{", "void func_80001(void) {"])
    src = f"{head}\n{body(rng)}\n}}\n"
    return [src, name, ""]


def python(source, name, header=""):
    from decomprepair import sentinel_local_repairs as m
    return m.variants(source, name, header)


args.python = python
FUNCTIONS = {"sentinel_local_repairs.variants": args}
