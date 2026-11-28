"""Generators for guarded_pointer_copy (tests/module_diff.py): `if (p != 0) { *p->x = ...; dead = ...; }` with a dead pointer to reuse."""


def source(rng):
    o, d = rng.sample(["p", "q", "src", "dst", "cur"], 2)
    ty = rng.choice(["u8", "s32", "T"])
    dty = ty if rng.random() > .1 else "u16"
    decls = f"    {ty} *{o};\n    {dty} *{d};\n" if rng.random() > .1 else f"    {dty} *{d};\n    {ty} *{o};\n"
    cond = rng.choice(["!= 0"] * 4 + ["!= NULL"] * 3 + ["!= 1"])
    store = rng.choice([f"*{o} = 1;", f"*({o} + 4) = x;"] * 6 + [f"*({o} + 4) = x;", f"*{o}++ = 2;", f"y = 3;", f"*q = {o};", f"*{o} == 1;"])
    mid = rng.choice([""] * 4 + ["        g();\n", f"        h({o});\n"])
    over = rng.choice([f"{d} = g2();"] * 6 + [f"{d} = {d} + 1;", f"{d} == 0;", f"{d} = h(&{d});"])
    jump = rng.choice([""] * 8 + ["        if (z) return;\n", "    lab:\n", "        goto out;\n"])
    nest = rng.choice([""] * 6 + ["        if (z) {\n            *p = 1;\n        }\n"])
    body = f"    {o} = a();\n    if ({o} {cond}) {{\n{nest}        {store}\n{mid}{jump}        {over}\n        use({d});\n    }}\n"
    if rng.random() < .1:
        body += f"    k = &{d};\n"
    pre = rng.choice([""] * 9 + [f"#define {d} zz\n"])
    return pre + "void f(int x) {\n" + decls + body + "}" + rng.choice(["", "\n"])


def variants(rng):
    header = rng.choice([""] * 9 + ["#define q 1\n", "#define dst 2\n"])
    arch = rng.choice([None, None, "mips", "mips", "arm"])
    return [source(rng), rng.choice(["f"] * 9 + ["g"]), header, arch]


FUNCTIONS = {"guarded_pointer_copy.variants": variants}
