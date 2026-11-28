"""Generators for join_store_else_copy (tests/module_diff.py)."""
NAME = "func_80001234"


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        ind = rng.choice(["    ", "\t"])
        cond = rng.choice(["t != 0xFF", "x", "a < b && c", "(p)"])
        arm = rng.choice(["setSlot(t, 1);", "f();", "x = (s32) g(1);", "y = 2;", "return;", "setSlot(t); goto out;", "(void) h(a);"])
        close_ = rng.choice(["}", "} ", "}  "])
        head = "%sif (%s) {\n%s    %s\n%s%s\n" % (ind, cond, ind, arm, ind, close_)
        if rng.random() < .1:
            head = head.replace("{\n", "{ ", 1)
        stmt = rng.choice(["*cmd = 4;", "x = y;", "p->f = 3;", "z = g(2);", "if (q) { r = 1; }", "lab: x = 1;", "*q == 4;", "w += 2;"])
        nxt = rng.choice(["r = update(v, &G);", "update(v);", "r = 3;", "if (z) { u(); }"])
        lines.append(head + ind + stmt + "\n" + ind + nxt)
        if rng.random() < .15:
            lines[-1] = lines[-1].replace("}", "} else { k(); }", 1)
    src = "void %s(s32 x) {\n%s\n}\n" % (NAME, "\n".join(lines))
    if rng.random() < .05:
        src = "#define A\n" + src
    return [src, NAME if rng.random() < .95 else "zz", rng.choice(["", "extern int G;"])]


FUNCTIONS = {"join_store_else_copy.variants": variants}
