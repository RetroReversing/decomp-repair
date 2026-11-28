"""Generators for result_debris_repairs (tests/module_diff.py): `__repair_result_NAME` copies and `v = K;` before a guard."""


def variants(rng):
    v = rng.choice(["var_s1", "temp", "x"])
    pre = rng.choice(["__repair_result_", ""])
    ty = rng.choice(["s32", "u8", "struct Foo *", "int"])
    decls = [f"    {ty} {v};"] if rng.random() < .8 else []
    if pre:
        decls.insert(0, f"    {ty} __repair_result_{v};" if rng.random() < .8 else f"    {ty} {v};")
    body = []
    if rng.random() < .8:
        body.append(f"    {pre}{v} = {rng.choice(['0', '-1', '0x10', '3'])};")
    cond = rng.choice(["a", f"b > 0", f"{v} == 2", "f(c)", "(x) && y"])
    block = [f"        use({pre}{v});" if rng.random() < .1 else "        g(a);", "        h(b);"]
    body.append(f"    if ({cond}) {{")
    body += block
    body.append("    }")
    if rng.random() < .15:
        body.append("    else { k(); }")
    if rng.random() < .3:
        body.append(rng.choice([f"    out = {pre}{v};", f"    p->{v} = 1;", f"    q({v});", f"    {v}x = 4;"]))
    if rng.random() < .3:
        body.insert(rng.randint(0, len(body)), f"    /* {v} = 1; */")
    src = "void walk(s32 a)\n{\n" + "\n".join(decls + body) + "\n}\n"
    if rng.random() < .15:
        src = "// " + v + " = 0;\n" + src
    return [src, "walk" if rng.random() < .95 else "none"]


FUNCTIONS = {"result_debris_repairs.variants": variants}
