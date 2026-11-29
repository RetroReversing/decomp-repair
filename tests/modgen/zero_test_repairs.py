"""Generators for zero_test_repairs: functions with a word local assigned once and only tested against zero (`if (x == 0)`), other word locals
that are dead at that point (so one can take its place), loops and branches around them, non-zero uses that make it refuse, and the
`char *p = global; s32 done = 0;` pointer shape of pointer_zero_identity."""
from . import common

HEADERS = ["", "", "typedef unsigned u32;", "typedef unsigned int u32;\n", "#define K 3\n", "#define x 1\n", "typedef volatile int vint;\n"]
ARCHS = ["mips"] * 6 + ["ppc", "x86", "arm", "thumb", "none", "mips64"]
WORDS = ["s32", "u32", "int", "unsigned int", "signed int", "s32", "s16", "u8"]


def test(rng, v):
    return rng.choice([f"{v} == 0", f"{v} != 0", f"{v} == 0", f"{v} != 0", f"{v} < 1", f"{v} == 1", f"!{v}", f"{v}"])


def source(rng):
    old = rng.choice(["x", "old", "done"])
    others = rng.sample(["y", "z", "t", "w"], rng.randint(0, 3))
    lines = ["void f(s32 a) {"]
    lines.append(f"    {rng.choice(WORDS[:5])} {old};")
    for o in others:
        lines.append(f"    {rng.choice(WORDS)} {o};")
    if rng.random() < .3:
        lines.append(f"    char *p = global;")
    pre = rng.choice([f"{old} = foo();", f"{old} = a;", f"{old} = 0;", f"{old} = a & 3;"])
    lines.append("    " + pre)
    if rng.random() < .25:
        lines.append(f"    {old} = bar({old}) ;" if rng.random() < .2 else f"    use(a);")
    shape = rng.choice(["if", "if", "loop", "two", "branch"])
    uses = 1 if shape != "two" else 2
    if shape == "if":
        lines.append(f"    if ({test(rng, old)}) {{ call(); }}")
    elif shape == "loop":
        lines.append(f"    while (a) {{ if ({test(rng, old)}) {{ call(); }} a--; }}")
    elif shape == "two":
        lines.append(f"    if ({test(rng, old)}) {{ call(); }}")
        lines.append(f"    if ({test(rng, old)}) {{ call2(); }}")
    else:
        lines.append(f"    if (a) {{ {old} = 1; }}")
        lines.append(f"    if ({test(rng, old)}) {{ call(); }}")
    if rng.random() < .15:
        lines.append(f"    use({old});")
    for o in others:
        if rng.random() < .7:
            lines.append(f"    {o} = foo();")
            lines.append(f"    use({o});")
    if rng.random() < .1:
        lines.append("    " + common.c_text(rng, 4).replace("\n", " "))
    if rng.random() < .2:
        lines.append("    s32 done = 0;")
    lines.append("}")
    text = "\n".join(lines) + "\n"
    if rng.random() < .08:
        text = text.replace("char *p = global;\n", "char *p = global;\n    s32 done = 0;\n", 1)
    return text


def pointer_source(rng):
    return rng.choice(["void f(void) { char *p = global; s32 done = 0; use(done); }\n", "void f(void) { u8 *q = g; u32 n = 0; use(n); }\n",
                       "void f(void) { void *q = g; int n = 0; char *r = h; s32 m = 0; use(n, m); }\n", "void f(void) { char *p; s32 done = 0; }\n",
                       "void f(void) { char *p = global; s32 done = 1; }\n"]) 


def args(rng):
    src = source(rng) if rng.random() < .85 else pointer_source(rng)
    return [src, rng.choice(["f"] * 15 + ["g"]), rng.choice(ARCHS), rng.choice(HEADERS)]


FUNCTIONS = {"zero_test_repairs.variants": args, "zero_test_repairs.pointer_zero_identity": args}
