"""Generators for guard_copy_hoist (tests/module_diff.py): `if (G) { V = E; ... }` arms with pure copies of parameters and locals."""
from . import common

VARS = ["j", "id", "k", "v"]
VALUES = ["(u8) action", "a", "(s32) b", "a + b", "b", "c", "(u8) a", "p->x", "foo(a)", "a++", "arr[a]", "&a", "a = b", "*q", "-a", "0", "(s16) c"]
GUARDS = ["id < 31", "a < b", "j > 3", "(a & 1)", "id == k", "c", "a == j"]


def source(rng):
    ind = "    "
    out = ["void f(s32 a, s32 b, u8 action) {"]
    out.append(ind + "s32 c;")
    for v in VARS[:rng.randint(2, 4)]:
        out.append(f"{ind}{rng.choice(['s32', 'u8', 'int', 'unsigned int'])} {v};")
    for _ in range(rng.randint(1, 4)):
        r = rng.random()
        if r < .75:
            v = rng.choice(VARS)
            arm = f"{ind}if ({rng.choice(GUARDS)}) {{\n{ind}    {v} = {rng.choice(VALUES[:8] * 2 + VALUES)};\n{ind}    c = 1;\n{ind}}}"
            if rng.random() < .15:
                arm += " else { c = 2; }"
            out.append(arm)
        elif r < .85:
            out.append(f"{ind}{rng.choice(VARS)} = {rng.choice(['a', '0', 'b + 1'])};")
        elif r < .9:
            out.append(f"{ind}foo({rng.choice(VARS)});")
        else:
            out.append(common.c_text(rng, 4))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"guard_copy_hoist.variants": variants}
