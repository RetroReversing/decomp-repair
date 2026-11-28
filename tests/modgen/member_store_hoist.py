"""Generators for member_store_hoist: plain assignments reading struct members, then a store to a member."""


def stmt(rng, locals_):
    d = rng.choice(locals_ + ["w->g"] * 1)
    e = rng.choice(["w->scroll", "w->scale * 2", "w->count + a", "b", "1", "w->f", "(w->scroll + w->scale)", "x->y", "foo(1)", "w->t[1]",
                    "*p", "&a", "a++", "volatile_v", "sizeof(int)", "-w->scale", "q.field", "u8"])
    op = rng.choice(["=", "=", "=", "+=", "-=", "<<=", "|="])
    return f"{d} {op} {e};"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    locals_ = ["a", "b", "c", "d"]
    n = rng.randint(1, 5)
    lines = [stmt(rng, locals_) if rng.random() < .8 else rng.choice(["return;", "g();", "if (a) { b = 1; }", "{", "}"]) for _ in range(n)]
    store = rng.choice(["w->f += delta;", "w->offset = a;", "w->scroll = 3;", "w->f -= b;", "w->f == 1;", "x->k = d;", "w->f = foo();", "w->f = *p;"])
    sep = rng.choice(["\n    ", "\n    ", "\n  ", "  "])
    body = "    " + sep.join(lines + [store])
    if rng.random() < .1:
        body += "\n    " + stmt(rng, locals_)
    src = f"void {name}(struct W *w, int a, int b, int delta) {{\n    int c, d;\n{body}\n}}\n"
    if rng.random() < .05:
        src = src.replace("\n    int c, d;", "\n    volatile int c;")
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"member_store_hoist.variants": args}
