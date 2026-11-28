"""Generators for member_store_declaration_order (tests/module_diff.py): runs of `BASE.m = v;` stores to one struct's members."""

MEMBERS = ["ob", "flag", "tc", "cn", "col", "pos"]


def struct(rng):
    ms = rng.sample(MEMBERS, rng.randint(3, 6))
    decls = []
    for m in ms:
        k = rng.random()
        decls.append(f"    s16 {m}[3];" if k < .3 else (f"    s8 {m}, extra_{m}[2];" if k < .4 else f"    s16 {m};"))
    if rng.random() < .1:
        decls.append("    void (*cb)(int);")
    kind = rng.choice(["typedef struct { %s } Vtx;", "struct Vtx { %s };", "typedef struct Vtx { %s } Vtx;"])
    return kind % ("\n" + "\n".join(decls) + "\n"), ms


def store(rng, base, m, idx_ok=True):
    op = rng.choice([".", "->", ".", " ->"])
    sub = ""
    if rng.random() < .4:
        sub = rng.choice(["[0]", "[1]", "[2]", "[ 0x1 ]", "[08]", "[00]"] if rng.random() < .1 else ["[0]", "[1]", "[2]", "[0x1]"])
    val = rng.choice(["1", "x + 2", "a", "f(1)", "i++", "y == 3", f"v.{m}", "b = 2", "0x10", "-1"] if rng.random() < .3 else ["1", "x", "0x10", "a + b", "c"])
    tail = rng.choice([";", ";", "; ", ";\t"])
    return f"    {base}{op}{m}{sub} = {val}{tail}"


def args(rng):
    st, ms = struct(rng)
    name = rng.choice(["f"] * 9 + ["a::b"])
    lines = []
    for _ in range(rng.randint(1, 3)):
        base = rng.choice(["v", "VERTS[buf][base + 1]", "p"])
        order = [rng.choice(ms + ["other"]) if rng.random() < .1 else m for m in ms]
        if rng.random() < .8:
            rng.shuffle(order)
        order = order[:rng.randint(2, len(order))]
        for m in order:
            lines.append(store(rng, base, m))
            if rng.random() < .1:
                lines.append(rng.choice(["    nop();", "    VERTS[1].flag = 0;", ""]))
    body = "\n".join(lines)
    where = rng.choice(["header", "source", "source", "header"])
    src = f"void {name}(void) {{\n{body}\n}}\n"
    header = ""
    if where == "header":
        header = st + "\n"
    else:
        src = st + "\n" + src
    if rng.random() < .1:
        header += "// " + st + "\n" + rng.choice(["", st])
    return [src, name if rng.random() < .95 else "zz", header]


FUNCTIONS = {"member_store_declaration_order.variants": args}
