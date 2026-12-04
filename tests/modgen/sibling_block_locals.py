"""Generators for sibling_block_locals (tests/module_diff.py): the same local declared in sibling inner blocks."""


def args(rng):
    ty = rng.choice(["f32", "Rec *", "s32", "u8 *", "unsigned int", "struct Foo *", "f32"])
    names = [rng.choice(["p", "dist", "len", "q"]) for _ in range(rng.randint(2, 4))]
    top = []
    if rng.random() < .3:
        top.append("    s32 e;")
    if rng.random() < .15:
        top.append(f"    {ty} {names[0]};")
    if rng.random() < .15:
        top.append("    s32 e2, e3;")
    lines = ["void upd(Rec *table, s32 n)", "{"] + top + ["    e = 0;"]
    for i, nm in enumerate(names):
        nty = ty if rng.random() < .8 else rng.choice(["f32", "s32", "u8 *"])
        head = rng.choice(["if (n > %d) {" % i, "while (n--) {", "else {", "for (e = 0; e < 3; e++) {"])
        if head == "else {":
            lines += ["    if (n == 99) {", "        w();", "    } else {"]
        else:
            lines.append("    " + head)
        init = rng.random() < .4
        decl = f"        {nty} {nm}{' = &table[e]' if init else ''};"
        if rng.random() < .1:
            decl = f"        {nty} {nm}, extra{i};"
        lines.append(decl)
        if rng.random() < .12:
            lines.insert(len(lines) - 1, "        w();")
        lines.append(f"        use({nm});")
        if rng.random() < .1:
            lines.append(f"        take(&{nm});")
        if rng.random() < .1:
            lines.append(f"        {nty} late;")
        if rng.random() < .1:
            lines.append("        { s32 z; z = 1; }")
        lines.append("    }")
    if rng.random() < .1:
        lines.insert(3, "    goto done;")
    lines += ["}"]
    src = "\n".join(lines) + "\n"
    return [src, rng.choice(["upd"] * 30 + ["none"])]


FUNCTIONS = {"sibling_block_locals.variants": args}
