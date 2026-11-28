"""Generators for shift_store_interleave (tests/module_diff.py): `field = e; field <<= k;` pairs and m2c's local-held pairs."""
from . import common

LVS = ["v->s", "v->t", "p->a.b", "arr[2]", "q.x", "v->s2", "m[i][j]", "x->y[3]"]
EXPR = ["st[0] * w", "st[1] * h", "a + b", "f(x)", "(s16) y", "v->s + 1", "z", "arr[2] * 3", "1"]
OPS = ["<<", "<<", "|", "&", "^", "+"]
KS = ["6", "0x10", "3U", "1u", "n", "0xFFu", "2"]


def pair(rng, l1, l2):
    sp = lambda: rng.choice([" ", "\n    ", "", "  "])
    op1, op2 = rng.choice(OPS), rng.choice(OPS[:5])
    return (f"{l1} = {rng.choice(EXPR)};{sp()}{l1} {op1}= {rng.choice(KS)};{sp()}{l2} = {rng.choice(EXPR)};{sp()}{l2} {op2}= {rng.choice(KS)};")


def m2c(rng, l1, l2):
    cast = lambda: rng.choice(["", "", "(s16) ", "(u8)"])
    sp = lambda: rng.choice([" ", "\n    "])
    mid = "".join(sp() + rng.choice(["t3 = f(x);", "u = 1;", "if (x) {", "y = z + 1;"]) for _ in range(rng.choice([0, 0, 1, 2, 5])))
    f = lambda: rng.choice([f"M2C_FIELD(arg0, s16 *, {rng.choice([4, 8])})", rng.choice(LVS)])
    a, b = f(), f()
    return f"{a} = {cast()}t1;{sp()}{a} = {cast()}(t1 << {rng.choice(['6', 'k', '0x2'])});{mid}{sp()}{b} = {cast()}t2;"


def source(rng):
    out = []
    for _ in range(rng.randint(0, 2)):
        l1, l2 = rng.sample(LVS, 2)
        kind = rng.random()
        out.append("    " + (pair(rng, l1, l2) if kind < .6 else m2c(rng, l1, l2) if kind < .9 else common.c_text(rng, 4)))
    if rng.random() < .1:
        out.append("    /* " + pair(rng, "v->s", "v->t") + " */")
    if rng.random() < .05:
        out.append("    int repair_pair_a;")
    body = "\n".join(out)
    s = "void func_80001000(Vtx *v) {\n" + body + "\n}\n"
    if rng.random() < .2:
        s = "void func_80002000(void) {\n    " + pair(rng, "v->s", "v->t") + "\n}\n" + s
    return s


def variants(rng):
    return [source(rng), rng.choice(["func_80001000"] * 6 + ["func_80002000", "missing"])]


FUNCTIONS = {"shift_store_interleave.variants": variants}
