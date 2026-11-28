"""Generators for store_flag_compare_inline (tests/module_diff.py): m2c flag webs `v = 1; if (!(cmp)) { v = 0; }` read in a later `if`."""
from . import common

FLAGS = ["var_v1_7", "var_v0_6", "v1", "v0"]
CMPS = ["x <= 0.0002f", "x >= (-0.0002f)", "a->y < 3", "p[1] > q", "x == y", "f(x) < 1", "a = 3 < 4", "z != 0", "s.t >= 2", "x", "(a) <= (b)"]
NAMES = ["func_80001234", "foo"]


def definition(rng, ind, var):
    cmp = rng.choice(CMPS)
    mid = "".join(f"{ind}{rng.choice(['t = 0.4f;', 'u = x + 1;', 'x = 2;', 'v = ' + var + ';', 'if (a) b = 1;', 'goto L;', 'a->y = 1;', 'return;'])}\n"
                  for _ in range(rng.choice([0, 0, 0, 1, 1, 2, 4])))
    reset = rng.choice([f"{{ {var} = 0; }}", f"{var} = 0;", f"{{\n{ind}    {var} = 0;\n{ind}}}", f"{var} = 1;"])
    return f"{ind}{var} = 1;\n{mid}{ind}if (!({cmp})) {reset}\n"


def source(rng, name):
    ind = rng.choice(["    ", "    ", "\t"])
    flags = rng.sample(FLAGS, rng.randint(1, 3))
    lines = ["    s32 " + ";\n    s32 ".join(flags) + ";"] if rng.random() < .8 else []
    if rng.random() < .1:
        lines = [f"    {rng.choice(['int', 'unsigned int', 'u8', 'char', 'float'])} {flags[0]};"] + lines
    for _ in range(rng.randint(1, 2)):
        for v in flags:
            if rng.random() < .85:
                lines.append(definition(rng, ind, v).rstrip("\n"))
        mid = rng.choice(["", "    t = 0.4f;", "    x = 1;", "    a->y = 2;", "    " + rng.choice(flags) + " = 3;", "    " + common.c_text(rng, 3)])
        if mid:
            lines.append(mid)
        reads = []
        for v in flags:
            reads.append(rng.choice([f"({v} ^ 1)", f"{v}", f"({v}^1)", f"( {v} ^ 1 )", f"{v}", f"{v} & 1"]))
        if len(reads) >= 2 and rng.random() < .7:
            a, b = reads[0], reads[1]
            test = rng.choice([f"((({a}) | ({b})) != 0)", f"(({a}) | ({b})) != 0", f"(({a} & {b}))", f"({a} & {b})", f"(({a}) && ({b}))", f"(({a} | {b}) != 0)"])
        else:
            test = rng.choice(reads)
        lines.append(f"    if ({test}) {{")
        lines.append("        t = 0.1f;")
        lines.append("    }")
        if rng.random() < .2:
            lines.append(f"    if ({rng.choice(flags)}) {{ y = 1; }}")
    brace = rng.choice([" {", "\n{"])
    return f"void {name}(s32 v){brace}\n" + "\n".join(lines) + "\n}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name), name if rng.random() < .95 else "other"]


FUNCTIONS = {"store_flag_compare_inline.variants": args}
