"""Generators for deleted_guard_keepalive (tests/module_diff.py): `*to = **from;` in a loop that steps several pointer locals."""


def args(rng):
    ty = rng.choice(["u16"] * 6 + ["float", "s32", "unsigned  short", "void", "struct S"])
    store = rng.choice(["*to = **from;"] * 5 + ["*to = *from;", "*to = ** from;", "*to = **to;", "*to = *to;", "*gTo = **from;", "*to=*from;"])
    arms = rng.choice([True, True, True, False])
    step = rng.choice(["to += 1;", "to++;", "++to;", "to = to + 1;"])
    tail_then = f"            {store}\n            {step}\n" if rng.random() < .85 else f"            {store}\n"
    tail_else = f"            {step}\n" if rng.random() < .85 else "            f();\n"
    if arms:
        mid = f"        if (*flag != 0) {{\n{tail_then}        }} else {{\n{tail_else}        }}\n"
    else:
        mid = f"        {store}\n        {step}\n"
    steps = "".join(f"        {rng.choice(['from += 1;', 'from++;'])}\n" if rng.random() < .9 else "" for _ in range(1))
    steps += rng.choice(["        i += 1;\n        flag += 1;\n", "        i += 1;\n", "        flag++;\n        i++;\n", "        flag += 1;\n        from++;\n"])
    loop = rng.choice(["while (i < 4) {\n", "for (i = 0; i < 4; i++) {\n", "do {\n"])
    close = "    } while (i < 4);\n" if loop.startswith("do") else "    }\n"
    if loop.startswith("for"):
        steps = steps.replace("        i += 1;\n", "").replace("        i++;\n", "")
    decls = f"    s32 *flag;\n    {ty} **from;\n    {ty} *to;\n    s32 i;\n"
    if rng.random() < .1:
        decls += "    s32 t_gk;\n"
    if rng.random() < .1:
        decls = decls.replace(f"{ty} *to;", f"volatile {ty} *to;")
    if rng.random() < .1:
        decls = decls.replace(f"{ty} *to;", f"{ty} **to;")
    pre = "    i = 0;\n    to = &copies;\n    from = &sources;\n    flag = &present;\n"
    lead = rng.choice(["", "    g();\n", "    q = 1;"]) 
    src = f"u16 **poll(void) {{\n{decls}\n{pre}{lead}\n    {loop}{mid}{steps}{close}    return &sources;\n}}\n"
    if rng.random() < .05:
        src = src.replace("    i = 0;", "#if 1\n    i = 0;\n#endif")
    if rng.random() < .3:
        src = src.rstrip("\n")
    return [src, rng.choice(["poll"] * 30 + ["z"])]


FUNCTIONS = {"deleted_guard_keepalive.variants": args}
