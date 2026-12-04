"""Generators for initializer_clusters (tests/module_diff.py): a call `f((a = 1, b = &x, c = buf, last));` among pointer and scalar locals, with address assignments around it."""


def args(rng):
    scalars = ["a", "b", "c", "d"]
    pointers = ["p", "q"]
    decls = []
    for s in scalars:
        if rng.random() < .9:
            decls.append(f"    {rng.choice(['s32', 's32', 'int', 'u8', 'u32'])} {s};")
    for pt in pointers:
        if rng.random() < .9:
            decls.append(f"    {rng.choice(['char', 'u8', 's32', 'struct S'])} *{pt};")
    arrays = rng.random() < .6
    if arrays:
        decls.insert(rng.randint(0, len(decls)), f"    {rng.choice(['u8', 'char', 's16'])} buf[{rng.choice(['4', '8', '0x10'])}];")
    if rng.random() < .3:
        rng.shuffle(decls)
    pre = []
    for _ in range(rng.randint(0, 3)):
        pre.append(rng.choice([f"p = &{rng.choice(['g', 'h'])};", "q = &g;", "x = y + 1;", "c = 4;", "d = x * 2;", "p = &g.field;", "q = buf;", "x = 5;"] * 3 + ["a = b;", "d = foo(1);", "if (x) { y = 1; }", "lab:", "x++;", "y = *z;"]))
    n = rng.randint(2, 4)
    items = []
    chosen = rng.sample(["a", "b", "c", "d", "p", "q"], n)
    if rng.random() < .08:
        chosen[-1] = chosen[0]
    for v in chosen:
        if v in ("p", "q"):
            val = rng.choice(["&g", "&h", "& g", "buf" if arrays else "&g"] if rng.random() < .93 else ["p", "x + 1", "3"])
        else:
            val = rng.choice(["1", "0x10", "7u", "3"] if rng.random() < .93 else ["&g", "p", "x + 1"])
        items.append(f"{v} = {val}")
    last = rng.choice(["cb", "cb", "cb", "x + 1", "a", "(cb)"])
    sep = rng.choice([", ", ",", " , "])
    call = f"    {rng.choice(['callee'] * 12 + ['g2', 'if'])}(({sep.join(items + [last])}))" + rng.choice([";", ";", ";", ""])
    post = []
    for _ in range(rng.randint(0, 3)):
        post.append(rng.choice(["use(p);", "use(q);", "use(p);", "use(a, b);", "z = p;", "use(buf);"] * 2 + ["p = &h;", "foo(&p);"]))
    macros = rng.choice(["", "", "", "#define cb 3\n", "#define g2(x) x\n", "#define use(x) x\n", "#define X 1\n"])
    body = "\n".join(decls + ["    " + s for s in pre] + [call] + ["    " + s for s in post])
    src = f"void f(int x) {{\n{body}\n}}\n"
    return [src, rng.choice(["f"] * 25 + ["h"]), macros]


FUNCTIONS = {"initializer_clusters.variants": args}
