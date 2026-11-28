"""Generators for guard_compare_first (tests/module_diff.py): guarded loops `if (a < n) { i = 0; ... }` with the counter declared and
assigned before and after, in single, paired and triple guards, with spoilers (side effects, mask tests, reads of the counter)."""
import random

CONDS = ["flag < n", "a > b", "x <= 4", "count >= limit", "(a < b)", "flags & 4", "p->n < 3", "f(x) < 2", "a << 2", "i < n", "x < y++", "a < b && c > d", "x == 1"]
INITS = ["i = 0;", "i = 1;", "j = 0x10;", "i = -1;", "i = - 2;", "i=0;", "i = 0u;", "k = 5;", "i += 1;", "n = 0;"]


def block(rng, tag):
    cond = rng.choice(CONDS)
    init = rng.choice(INITS)
    inner = rng.choice(["    do { x++; } while (x < 3);", "    a = b;", "    foo();", "    i++;" if rng.random() < .3 else "    y = 1;"])
    brace = rng.choice([" {\n", "\n{\n", "{\n"])
    return f"    if ({cond}){brace}        {init}\n    {inner}\n    }}\n"


def variants(rng):
    lines = []
    for v in ("i", "j", "k"):
        if rng.random() < .9:
            lines.append(f"    {rng.choice(['s32', 'u32', 'unsigned int', 'register int', 'int'])} {v};")
    if rng.random() < .3:
        lines.append(f"    {rng.choice(['s32', 'u32'])} {rng.choice(['guard_value', 'guard_value_2', 'x'])};")
    lines.append("")
    pre = rng.choice(["    i = 0;\n", "    i = n;\n", "    j = 2;\n", "    k = 1;\n", ""])
    body = "\n".join(lines) + "\n" + pre
    for _ in range(rng.randint(1, 4)):
        body += block(rng, 0)
        if rng.random() < .4:
            body += rng.choice(["    i = 5;\n", "    j = foo(i);\n", "    k = 2;\n", "    x = i;\n", "    i = 0;\n    j = 1;\n"])
    if rng.random() < .1:
        body += "#define X\n"
    head = rng.choice(["void %s(void) {", "s32 %s(s32 arg0) {", "void %s(s32 arg0, s32 arg1)\n{"]) % "func_80001234"
    src = head + "\n" + body + "}\n"
    if rng.random() < .2:
        src = "void other(void) {\n    if (a < b) { i = 0; }\n}\n" + src
    return [src, "func_80001234" if rng.random() < .96 else "nothere"] + ([rng.choice(["mips", "mips", "arm"])] if rng.random() < .9 else [])


FUNCTIONS = {"guard_compare_first.variants": variants}
