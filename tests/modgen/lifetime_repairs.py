"""Generators for lifetime_repairs: extern array indices, float scalar redefinitions, repeated pointer-field loads."""
from . import common

ARR = ["tab", "D_80001000", "arr"]
LOADS = ["*(void **)((char *)a + 0x10)", "*(void **) ((s8 *)b + 8)", "*( void ** )( ( u8 * ) a + 0x4 )", "*(void **)((char *)c + 0x10)"]


def source(rng):
    pre = []
    for a in ARR:
        if rng.random() < .6:
            pre.append(rng.choice([f"extern u8 {a}[];", f"extern unsigned short {a}[ ] ;", f"extern const char {a}[];", f"u8 {a}[4];"]))
    out = ["void f(s32 i, s32 j, void *a) {"]
    for _ in range(rng.randint(1, 8)):
        r = rng.random()
        if r < .2:
            out.append(f"    x = {rng.choice(ARR)}[{rng.choice('ij')}];")
        elif r < .3:
            out.append(f"    {rng.choice(ARR)}[{rng.choice('ij')}] = 0;")
        elif r < .4:
            out.append(f"    {rng.choice(['f32', 'f64', 'float', 'double'])} {rng.choice(['fv', 'g'])};")
        elif r < .65:
            v = rng.choice(["fv", "g"])
            out.append(f"    {v} = {rng.choice(['1.0f', 'g + 1', 'fv * 2', 'h(3)', 'a->x'])};")
        elif r < .72:
            out.append(f"    h({rng.choice(['fv', 'g', '&fv', '&g'])});")
        elif r < .8:
            out.append(f"    {rng.choice(['for (;;) {', 'while (1) {', 'goto L;', 'switch (i) {'])}")
        elif r < .9:
            out.append(f"    {rng.choice(['{', '}', '{ ', 'if (i) {', '} else {'])}")
        elif r < .96:
            ld = rng.choice(LOADS)
            out.append(f"    {rng.choice(['x = ', 'y = ', 'h(', 'M2C_FIELD(', 'q->p = '])}{ld}{rng.choice([';', ');', ')'])}")
        else:
            out.append("    " + common.c_text(rng, 4))
    out.append("}")
    return "\n".join(pre) + "\n" + "\n".join(out)


def targeted(rng):
    """A block with two stores, then two loads of the same field and a pending call between."""
    ld = rng.choice(LOADS)
    stmts = [f"    p->a = 1;", f"    q = z;", f"    x = {ld};", rng.choice(["    r = 2;", "    h(1);", "    r = 3;"]), f"    y = {ld};"]
    if rng.random() < .3:
        stmts.insert(0, "    if (i) {")
        stmts.append("    }")
    return "void f(s32 i, void *a) {\n    s32 fv;\n    f32 g;\n" + "\n".join(stmts) + "\n    fv = 1; g = 2;\n    fv = 3;\n    q = fv;\n    fv = 4;\n    q = fv;\n    fv = 5;\n    q = fv;\n}"


def variants(rng):
    s = targeted(rng) if rng.random() < .5 else source(rng)
    if rng.random() < .5:
        s = s.replace("    s32 fv;\n    f32 g;\n", f"    {rng.choice(['f32', 'double'])} fv;\n    {rng.choice(['f32', 'float'])} g;\n")
    return [s, rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"lifetime_repairs.variants": variants}
