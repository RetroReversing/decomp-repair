"""Generators for phantom_local_repairs (tests/module_diff.py): functions with switch cases, nested blocks, declarations."""
import random

from . import common

NAMES = ["func_80001234", "foo", "bar"]


def stmts(rng, depth, ind):
    out = []
    for _ in range(rng.randint(0, 4)):
        k = rng.random()
        if k < .2:
            out.append(f"{ind}{rng.choice(['s32', 'int', 'u8', 'unsigned int', 'float', 'const s16', 'register int', 'struct S *'])} {rng.choice(['a', 'b', 'tmp', 'v0'])}{rng.choice(['', ' = 0', '[4]'])};")
        elif k < .45 and depth < 3:
            head = rng.choice(["if (x)", "while (y > 0)", "for (i = 0; i < 4; i++)", "do", "if (a) {\n" + ind + "    z = 1;\n" + ind + "} else", "switch (x)"])
            body = stmts(rng, depth + 1, ind + "    ")
            if head == "switch (x)":
                body = [f"{ind}    case 1:", f"{ind}    case 2:", f"{ind}        q = 2;", f"{ind}    default :",
                        f"{ind}        s32 loc;"] + body + [f"{ind}    case 3: {{"] + stmts(rng, depth + 1, ind + "        ") + [f"{ind}    }}"]
            nl = rng.choice([" {", "\n" + ind + "{", " { x = 1;"])
            out.append(f"{ind}{head}{nl}")
            out += body
            out.append(f"{ind}}}")
        elif k < .55:
            out.append(f"{ind}{rng.choice(['case 4:', 'default:', 'foo::bar:', 'case X: y = 1;', '/* case 1: */', 'x = (int[]){ 1 };', 'int q[2] = { 1, 2 };'])}")
        elif k < .6:
            out.append(f"{ind}phantom_wide = 1;" if rng.random() < .5 else f"{ind}long long phantom_wide2;")
        else:
            out.append(ind + rng.choice(["x = 1;", "y = x + 2;", "return;", "goto out;", "else", common.c_text(rng, 3)]))
    return out


def source(rng, name):
    params = rng.choice(["(s32 arg0)", "(u8 a, s16 b, float f)", "(void)", "(int a,\n int b)", "()", "(struct S *p)", "(const u32 a, char c)"])
    brace = rng.choice([" {", "\n{", "{"])
    body = "\n".join(stmts(rng, 0, "    "))
    pre = rng.choice(["", "", "/* { */\n", "int g;\n"])
    return f"{pre}void {name}{params}{brace}\n{body}\n}}\n" if rng.random() < .95 else f"{pre}void {name}{params}{brace}\n{body}"


def args(rng):
    name = rng.choice(NAMES)
    src = source(rng, name if rng.random() < .93 else "other")
    near = rng.choice([None, None, rng.randint(-3, 30)])
    if rng.random() < .3:
        return [src, name, near, rng.choice([0, 1, 5, 48, 100])]
    return [src, name, near]


FUNCTIONS = {"phantom_local_repairs.variants": args}
