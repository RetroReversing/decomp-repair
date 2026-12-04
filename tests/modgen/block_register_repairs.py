"""Generators for block_register_repairs (tests/module_diff.py): symbol pointers, loops sharing a temporary, do-while counting loops, `if (v != 0)` tests."""
from . import common


def loop(rng, var, tmp, kind):
    body = f"        {tmp} = {rng.choice(['f(i)', '0', 'k + 1'])};\n        g({tmp});\n"
    step = f"        {var}++;\n"
    cond = rng.choice([f"{var} < 8", f"({var} + 1) <= 4", f"{var} < n", f"c"])
    if kind == 0:
        return f"    {var} = 0;\n    do {{\n{body}{step}    }} while ({cond});"
    if kind == 1:
        return f"    for ({var} = 0; {var} < n; {var}++) {{\n{body}    }}"
    if kind == 2:
        return f"    while ({var} < n) {{\n{body}{step}    }}"
    return f"    {var} = 0;\n    do {{\n{body}        ++{var};\n    }} while ({cond});"


def source(rng, name):
    ptr = rng.random() < .5
    lines = []
    decls = ["    s32 i;", "    s32 j;", "    s32 t;", "    s32 k;", "    s32 n;", "    s32 c;"]
    pre = ""
    if ptr:
        form = rng.choice([0, 1])
        decls.append("    s16 *p;" if form == 1 else "    s16 *p = &G;")
        if form == 1:
            lines.append("    p = &G;")
        lines.append(rng.choice(["    memset(p, 0, 8);", "    p[i] = 1;", "    q = &p;", "    p++;"]))
        lines.append(rng.choice(["    x = p[2];", "    x = p[i];", "    q = &p[1];"]))
    for r in range(rng.randint(1, 3)):
        var = rng.choice(["i", "i", "j"])
        lines.append(loop(rng, var, rng.choice(["t", "t", "k"]), rng.randint(0, 3)))
    if rng.random() < .5:
        decls.append("    s32 v;")
        lines.append(rng.choice(["    if (v != 0) {\n        g(v);\n    }", "    if (v != 0) g(1);", "    if (k != 0) {\n        h();\n    }"]) * rng.randint(1, 2))
    if rng.random() < .1:
        lines.append(rng.choice(["    continue;", "    asm(\"nop\");", "    t = 3;", "    i = 2;"]))
    if rng.random() < .1:
        lines.insert(0, "    i = 0;")
        lines.insert(1, "    j = 5;")
    pre = rng.choice(["", "", "extern s16 G;\n", "static inline int repair_nonzero(int v) { return v; }\n"]) if rng.random() < .3 else ""
    return f"{pre}void {name}(s32 a) {{\n" + "\n".join(decls) + "\n" + "\n".join(lines) + "\n}\n"


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    return [source(rng, name if rng.random() < .96 else "other"), name]


FUNCTIONS = {"block_register_repairs.variants": args}
