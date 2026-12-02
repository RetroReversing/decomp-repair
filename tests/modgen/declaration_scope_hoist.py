"""Generators for declaration_scope_hoist (tests/module_diff.py): locals declared in inner blocks, m2c `spXX` names among them."""


def args(rng):
    def nm():
        return rng.choice(["sp164", "sp16C", "sp174", "sp17C", "sp184", "sp18C", "sp0", "sp00F", "sp1", "count", "tmp", "i", "var_a0"])
    ty = rng.choice(["f32 *", "s32 ", "u8 *", "unsigned int ", "struct Foo *", "return "])
    top = [f"    {ty}{n};" for n in rng.sample(["sp164", "sp16C", "sp17C", "sp18C", "count", "j", "sp0"], rng.randint(0, 5))]
    if rng.random() < .1:
        top.append("    s32 a, b;")
    lines = ["s32 cast(f32 *a, void *b)", "{"] + top + [""] + ["    count = 0;"]
    inner = []
    used = set()
    for _ in range(rng.randint(1, 4)):
        n = nm()
        if n in used:
            continue
        used.add(n)
        inner.append(f"        {ty}{n};")
    lines += ["    if (b != NULL) {"] + inner
    if rng.random() < .15:
        lines += ["        { s32 shared; shared = 1; }"]
    for n in sorted(used):
        lines.append(f"        {n} = &a[{rng.randint(0, 5)}];" if rng.random() < .85 else f"        use(&{n});")
    if rng.random() < .15:
        lines += ["        struct { s32 q; } inner;"]
    lines += ["        count = use(" + ", ".join(sorted(used)) + ");", "    }"]
    if rng.random() < .2:
        lines += ["    else {", f"        {ty}{nm()};", "        w();", "    }"]
    if rng.random() < .1:
        lines += ["    if (b) { " + f"{ty}{nm()}; z(); " + "}"]
    lines += ["    return count;", "}"]
    src = "\n".join(lines) + "\n"
    if rng.random() < .05:
        src = src.replace("count = 0;", "#define K 1")
    return [src, rng.choice(["cast"] * 30 + ["nope"])]


FUNCTIONS = {"declaration_scope_hoist.variants": args}
