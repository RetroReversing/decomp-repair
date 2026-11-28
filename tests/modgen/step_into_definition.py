"""Generators for step_into_definition.variants: `v = E;` ... `v = v OP K;` pairs inside one block."""


def pair(rng, v):
    expr = rng.choice(["rec->count", "a + b", "foo(x)", "*p", "arr[i]", "(a | b)", "x ? 1 : 2", "f(a, b)", "g(1,2) + 1", "q.r", "-x", "(a)(b)", "s->t.u", "a, b", "if (x) y"])
    first = f"    {v} = {expr};"
    mid = rng.choice(["", "", "    o->x = 1;", "    p[3] = 4;", f"    use({v});", f"    {v};", "    foo();", "    if (a) {", "    }", "    lab:", "    x = a ? b : c;", "    // c"])
    op = rng.choice(["+", "-", "&", "|", "^", "<<"])
    k = rng.choice(["2", "0x10", "1u", "7UL", "x"])
    step = rng.choice([f"    {v} = {v} {op} {k};", f"    {v} {op}= {k};", f"    {v}++;", f"    {v}--;", f"    {v} = {v} {op}{k};", f"    {v} == 1;", f"    {v} = {v} + {k} ;"])
    return "\n".join(x for x in (first, mid, step) if x)


def source(rng):
    names = rng.sample(["v", "w", "cnt", "k"], 3)
    decls = [rng.choice([f"    s32 {n};", f"    u8 {n};", f"    unsigned int {n};", f"    struct S *{n};", f"    s32 {n}, z;"]) for n in names]
    body = [pair(rng, rng.choice(names)) for _ in range(rng.randint(1, 4))]
    if rng.random() < .15:
        body.append(f"    foo(&{names[0]});")
    if rng.random() < .1:
        body.insert(0, "    #define Q 1")
    return "void f(void) {\n" + "\n".join(decls) + "\n" + "\n".join(body) + "\n}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"step_into_definition.variants": args}
