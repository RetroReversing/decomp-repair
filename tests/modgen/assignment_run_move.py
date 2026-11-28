"""Generators for assignment_run_move (tests/module_diff.py): runs of m2c-style assignments at one indent."""
import random
from . import common

LHS = ["best", "kind", "hitTarget", "savedPlayer", "pos", "surface", "temp_v0", "var_a1", "local.x", "local.y", "sp10", "D_80001000", "arg0->x", "arg1[2]",
       "*arg2", "obj.field", "x", "y", "(*p).z", "((s32 *) q)[1]", "a.b[3]"]
RHS = ["d", "1", "gTarget", "gPlayer", "hitPos", "NULL", "best", "temp_v0 + 1", "local.x", "arg0->y", "*arg1", "(s32) y", "(u8) kind", "x * 2", "func_80001000(3)",
       "sizeof(int)", "pos", "var_a1", "0x10", "y == 3", "a << 2", "D_80001000", "local.y"]


def line(rng, indent):
    r = rng.random()
    lhs, rhs = rng.choice(LHS), rng.choice(RHS)
    if r < .04:
        return f"{indent}{lhs} += {rhs};"
    if r < .08:
        return f"{indent}{lhs}++;"
    if r < .12:
        return f"{indent}if ({rhs}) {{"
    if r < .15:
        return f"{indent}{lhs} = {rhs}; // note"
    if r < .17:
        return f"{indent}// {lhs} = {rhs};"
    return f"{indent}{lhs} = {rhs};" + rng.choice(["", "", "", " ", "\t"])


def source(rng):
    out = []
    for _ in range(rng.randint(1, 3)):
        indent = rng.choice(["    ", "    ", "\t", "        "])
        for _ in range(rng.randint(1, 10)):
            out.append(line(rng, indent if rng.random() < .93 else rng.choice(["    ", "  "])))
        out.append(rng.choice(["}", "", "    return 0;", common.c_text(rng, 3)]))
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f", "func_80001000"])]


FUNCTIONS = {"assignment_run_move.variants": variants}
