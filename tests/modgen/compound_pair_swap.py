"""Generators for compound_pair_swap: `V = X; V *= Y;` pairs on float locals and parameters, with the unsafe operand shapes."""
NAMES = ["f", "func_80001234"]
OPERANDS = ["(f32) count", "p->rate", "a", "b * 2", "q[1]", "(f32) n + 1", "foo(a)", "x++", "1.5f", "2", "0.5", "d", "(double) a", "t", "k.m", "sizeof(int)", "a, b", "c ? a : b", "x = 2", "1e3"]


def args(rng):
    name = rng.choice(NAMES)
    decl = rng.choice(["f32 t;", "float t, u;", "f32 t = 0.0f;", "s32 t;", "f32 *t;", "f32 u, t;", "float u = 1, t;"])
    stmts = []
    for _ in range(rng.choice([1, 1, 2, 3])):
        v = rng.choice(["t", "t", "t", "u", "w"])
        op = rng.choice(["*", "*", "+", "-", "/"])
        x, y = rng.choice(OPERANDS), rng.choice(OPERANDS)
        if rng.random() < .1:
            y = v + " + 1"
        gap = rng.choice(["\n    ", " ", "  ", "\n\n    "])
        lead = rng.choice(["    ", "\n    ", "  "])
        stmts.append("%s%s = %s;%s%s %s= %s;" % (lead, v, x, gap, v, op, y))
        if rng.random() < .3:
            stmts.append("    z = 1;")
    body = "\n".join(stmts)
    vol = "    volatile int vv;\n" if rng.random() < .07 else ""
    sig = rng.choice(["f32 a, f32 b", "float a, f32 *p", "int a", "f32 a, float b"])
    src = "void %s(%s) {\n    %s\n%s%s\n}\n" % (name, sig, decl, vol, body)
    if rng.random() < .1:
        src = src.replace("{\n", "{ /* c */\n", 1)
    return [src, name if rng.random() < .96 else "zz"]


FUNCTIONS = {"compound_pair_swap.variants": args}
