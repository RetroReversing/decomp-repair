"""Generators for lockstep_pointer_fold (tests/module_diff.py): a derived pointer set before a do-while and stepped with the record pointer."""

TYPES = ["u8", "s8", "u16", "s16", "u32", "s32", "f32", "void", "char", "float", "int", "unsigned char", "unsigned short"]


def args(rng):
    q, p = rng.choice([("var_s0", "var_s1"), ("q", "p"), ("b", "a")])
    qt = rng.choice(TYPES[:6]) if rng.random() < .7 else rng.choice(TYPES)
    pt = qt if rng.random() < .6 else rng.choice(TYPES)
    k = rng.choice(["2", "0x4", "8", "0x10", "2"])
    step = rng.choice(["0x1C", "4", "0x10", "1"])
    qstep = step if rng.random() < .9 else "8"
    decls = []
    if rng.random() < .95:
        decls.append(f"    {qt} *{q};")
    if rng.random() < .95:
        decls.append(f"    {pt} *{p};")
    decls.append("    s32 n;")
    set_ = f"    {q} = {p} + {k};"
    pre = [set_]
    if rng.random() < .25:
        pre = ["    if (c) {", f"        {q} = {p} + {k};", "    } else {", f"        {q} = {p} + {k};", "    }"]
    if rng.random() < .15:
        pre = ["    if (c)", "    {", "    }", "    else", "    {", "    }"] if False else pre
    reads = [f"        *(u16 *)((char *) {q} + 0) = {rng.randint(0, 9)};", f"        n = *(s32 *)((char *) {q} + 2);", f"        x = {q}[1];"]
    body = [rng.choice(reads) for _ in range(rng.randint(1, 3))]
    if rng.random() < .1:
        body.append(f"        {q} = {p} + 3;")
    if rng.random() < .1:
        body.append(f"        n = {q} - {p};")
    steps = [f"        {p} += {step};", f"        {q} += {qstep};"]
    if rng.random() < .3:
        steps.reverse()
    if rng.random() < .1:
        steps.insert(1, f"        n = (s32){q};")
    loop = ["    do {", *body, *steps, "    } while (n != 0xFFFF);"]
    tail = []
    if rng.random() < .1:
        tail = [f"    y = {q};"]
    if rng.random() < .1:
        pre.insert(0, f"    {p} = arg;")
        pre.append(f"    {p} = arg2;") if rng.random() < .5 else None
    src = "void f(void) {\n" + "\n".join(decls + pre + loop + tail) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"lockstep_pointer_fold.variants": args}
