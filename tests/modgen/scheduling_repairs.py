"""Generators for scheduling_repairs (tests/module_diff.py): chained zero stores, void tail calls, empty wait loops, terminal conjunctions."""
from . import common

VARS = ["a", "b", "c"]


def tail_conjunction(rng):
    terms = [f"{rng.choice(['x', 'y', 'idx', 'n'])} {rng.choice(['<', '<=', '>', '>=', '==', '!='])} {rng.choice(['0', '1', '-1', '0x10', '255U', '- 2'])}" for _ in range(rng.randint(1, 7))]
    if rng.random() < .2:
        terms[0] = rng.choice(["f(x)", "x[1] < 3", "(x) < 3", "((x < 3))"])
    cond = " && ".join(terms)
    if rng.random() < .2:
        cond = f"({cond})"
    inner = rng.choice(["        g();\n", "        g();\n        h();\n", "        goto out;\n", "        break;\n", "        x = a ? b : c;\n", "        case1: g();\n", ""])
    return f"    if ({cond}) {{\n{inner}    }}\n"


def body(rng, void):
    decls = "".join(f"    {rng.choice(['s32', 's32', 'u32', 'int', 's16'])} {v};\n" for v in VARS if rng.random() < .85)
    if rng.random() < .1:
        decls += "    s32 *q;\n"
    stmts = []
    for _ in range(rng.randint(0, 4)):
        k = rng.random()
        if k < .3:
            a, b = rng.choice(VARS), rng.choice(VARS)
            stmts.append(f"    {a} = ({b} = {rng.choice(['0', '1', '0x10', '5U', '0L'])});")
        elif k < .45:
            stmts.append(rng.choice(["    while (*reg) { }", "    while ((*reg & 1) == 0) {\n    }", "    while (x) {}", "    while (x) { y(); }", "    while (a < 3);"]))
        elif k < .6:
            stmts.append("    " + rng.choice(["foo(1, 2);", "if (x) { y(); }", "{ z(); }", "return;", "x = 1;"]))
        elif k < .8:
            stmts.append(tail_conjunction(rng).rstrip("\n"))
        else:
            stmts.append("    " + common.c_text(rng, 4))
    last = rng.choice(["    bar(1);", "    bar(a, b);", "    if (x) bar();", "    return bar(1);", "    x = 3;", "    while (z) {}", "", "    sizeof(x);", "    if (x) {\n        g();\n    }"])
    if rng.random() < .35:
        last = tail_conjunction(rng).rstrip("\n")
    return decls + "\n".join(stmts) + "\n" + last + rng.choice(["\n", "\n\n  ", ""])


def args(rng):
    name = rng.choice(["func_80001000", "foo"])
    void = rng.random() < .75
    sig = rng.choice([f"void {name}(void)", f"void {name}(s32 x)", f"s32 {name}(void)", f"static void {name}(int x, int y)", f"void\n{name}(void)"])
    if not void:
        sig = f"s32 {name}(void)"
    src = f"{sig} {{\n{body(rng, void)}}}" + rng.choice(["", "\n"])
    if rng.random() < .05:
        src = src.replace("bar", "asm")
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"scheduling_repairs.variants": args}
