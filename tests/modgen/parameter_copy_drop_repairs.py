"""Generators for parameter_copy_drop_repairs: `var_s4 = arg2;` copies of parameters with matching declarations, plus spoilers."""


def args(rng):
    ptypes = [("s32", "arg0"), ("void *", "arg1"), ("s32", "arg2"), ("u32", "arg3")]
    sig = ", ".join(f"{t}{'' if t.endswith('*') else ' '}{n}" for t, n in ptypes)
    if rng.random() < .05:
        sig = "void"
    lines = []
    copies = []
    for _ in range(rng.randint(1, 3)):
        local = rng.choice(["var_s4", "var_s5", "start", "size"])
        t, p = rng.choice(ptypes)
        if rng.random() < .1:
            t = rng.choice(["s32", "u32", "void *"])
        star = "*" if t.endswith("*") else ""
        decl = rng.choice([f"{t.strip()}{'' if star else ' '}{local};", f"{t.strip()} {star}{local};" if not star else f"{t}{local};",
                           f"{t.strip()} {local}, other;", f"s32 {local};"])
        if (local, p) in copies:
            continue
        copies.append((local, p))
        lines.append(("decl", decl))
    body = [d for k, d in lines]
    for local, p in copies:
        body.append(f"{local} = {p};")
        k = rng.random()
        if k < .4:
            body.append(f"if (arg3 == 0) {{ {local} &= 0xFFFC; }}")
        elif k < .5:
            body.append(f"foo(&{local});")
        elif k < .6:
            body.append(f"{p} = 1;")
        body.append(f"g(arg1, 2, {local} | 0x1000, arg0);")
    if rng.random() < .15:
        body.insert(rng.randint(0, len(body)), "L1:")
        body.append("goto L1;")
    if rng.random() < .1:
        body.insert(0, "#if 1")
    if rng.random() < .1:
        body.append("asm(\"nop\");")
    src = f"void func_80001({sig}) {{\n    " + "\n    ".join(body) + "\n}\n"
    return [src, rng.choice(["func_80001"] * 9 + ["other"]), ""]


FUNCTIONS = {"parameter_copy_drop_repairs.variants": args}
