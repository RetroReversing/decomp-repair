"""Generators for stray_global_call_argument (tests/module_diff.py): m2c-shaped display-list code with a stray trailing global argument."""
from . import common

NAMES = ["func_80001234", "foo", "bar"]
GLOBALS = ["sCursor", "gCursor", "D_80001000"]
CALLEES = ["helper", "emit", "func_80002000"]


def args_of(rng, g, n):
    out = [rng.choice(["e->id", "a", "1", "(s32) x", "f(1, 2)", "b[2]"]) for _ in range(n)]
    out.append(g)
    if rng.random() < .1:
        out[0] = g
    return ", ".join(out)


def source(rng, name):
    g = rng.choice(GLOBALS)
    callees = rng.sample(CALLEES, rng.randint(1, 2))
    n = {c: rng.randint(0, 2) for c in callees}
    pre = []
    shared = rng.random() < .5
    if rng.random() < .85:
        pre.append(f"extern void *{g};" if rng.random() < .9 else f"extern void *{g}[4];")
    for c in callees:
        sig = ", ".join(["s32"] * n[c] + ["void *"]) if rng.random() < .9 else ", ".join(["s32"] * (n[c] + 1) + ["s32"])
        pre.append(f"s32 {c}({sig});")
    params = rng.choice(["s32 a", f"s32 a, void *{g}", "void"])
    lines = []
    for _ in range(rng.randint(1, 4)):
        c = rng.choice(callees)
        gg = g if rng.random() < .9 else "other"
        k = n[c] if rng.random() < .93 else n[c] + 1
        lines.append(f"    {c}({args_of(rng, gg, k)});")
        if rng.random() < .2:
            lines.append(f"    {g} += 1;")
    if rng.random() < .15:
        lines.insert(0, rng.choice([f"    s32 {g};", f"    void *{g} = 0;", f"    s32 {g}, q;"]))
    if rng.random() < .1:
        lines.append(common.c_text(rng, 3))
    text = "\n".join(pre) + f"\nvoid {name}({params}) {{\n" + "\n".join(lines) + "\n}\n"
    return text


def header(rng):
    return rng.choice(["", "", "", "extern void *sCursor;\n", "extern s32 gCursor;", "s32 helper(s32, void *);", "/* extern int sCursor; */", "extern int D_80001000 = 1;"])


def args(rng):
    name = rng.choice(NAMES)
    a = [source(rng, name if rng.random() < .95 else "other"), name]
    if rng.random() < .6:
        a.append(header(rng))
    return a


FUNCTIONS = {"stray_global_call_argument.variants": args}
