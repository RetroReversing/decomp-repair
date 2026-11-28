"""Generators for argument_weight_scope (tests/module_diff.py): calls naming a parameter used elsewhere, pointer locals holding a symbol's address."""


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    params = rng.choice(["s32 arg0, s32 arg1", "u8 *arg0", "s32 a[], s32 b", "void", "s32 arg0"])
    plist = [p.split()[-1].split("[")[0].lstrip("*") for p in params.split(",")] if params != "void" else ["x"]
    ptr = rng.random() < .6
    sym = rng.choice(["gOptionChoice", "D_80001", "arg0"])
    lines = []
    if ptr:
        lines.append(f"    do {{ t = {sym}; }} while (0);" if rng.random() < .5 else f"    t = {sym};")
    for _ in range(rng.randint(1, 5)):
        p = rng.choice(plist)
        k = rng.random()
        if k < .35:
            lines.append(f"    func({p}, {rng.choice(plist)}, &sp);")
        elif k < .5:
            lines.append(f"    if ({p}) {{ func2({p}); }}")
        elif k < .6:
            lines.append(f"    while ({p}) {{ x++; }}")
        elif k < .7:
            lines.append(f"    do {{ func3({p}); }} while (0);")
        elif k < .8:
            lines.append("    other(1, 2);")
        else:
            lines.append(f"    y = {p} + t[0];" if ptr else f"    y = {p};")
    if ptr:
        lines.append("    z = t[0] + t[1];")
    decl = ("    u8 *t;\n" if ptr else "") + rng.choice(["", "    s32 sp;\n", "    extern s32 q;\n"])
    if rng.random() < .1:
        decl += "    u8 *u;\n"
    body = "\n".join(lines)
    if rng.random() < .05:
        body += "\n    asm(\"nop\");"
    if rng.random() < .05:
        body = body.replace("    func", "#if 1\n    func", 1)
    src = f"void {name}({params}) {{\n{decl}{body}\n}}\n"
    return [src, name]


FUNCTIONS = {"argument_weight_scope.variants": args}
