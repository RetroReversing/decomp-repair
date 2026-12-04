"""Generators for loop_symbol_base_block (tests/module_diff.py): a byte array's address added to an index inside loops."""


def use(rng, sym, base):
    x = rng.choice(["i * 0xC", "i * 12", "j + k", "i", "(i << 2) + 1", "a[i] & 3", "g(i, 1) * 2"])
    tail = rng.choice(["", "", "", "[0]", "(1)"])
    if rng.random() < .55:
        return f"({x}) + {base}{tail}"
    return f"{base}{tail} + ({x})"


def args(rng):
    sym = rng.choice(["D_80100000", "tbl"])
    kind = rng.choice(["u8", "char", "s8", "unsigned char", "s32", "u16", "signed char"] * 2)
    local = "__base_" + sym
    held = rng.random() < .35
    base = local if held or rng.random() < .1 else sym
    lines = ["    s32 i;", "    s32 j;", "    s32 k;"]
    if held:
        lines.append(f"    u8 *{local};")
        lines.append(f"    {local} = {sym};")
    stmts = []
    for _ in range(rng.randint(1, 3)):
        call = rng.choice([f"f(x, {use(rng, sym, base)}, y);", f"p = {use(rng, sym, base)};", f"q({use(rng, sym, base)});"])
        stmts.append("        " + call)
    loop = rng.choice(["for (i = 0; i < 4; i++) {", "while (i < 3) {", "do {", "L1:"])
    inner = "\n".join(stmts)
    if loop == "do {":
        body = f"    do {{\n{inner}\n    }} while (i < 2);"
    elif loop == "L1:":
        body = f"    L1:\n{inner}\n    if (j) {{\n        goto L1;\n    }}"
    else:
        body = f"    {loop}\n        for (j = 0; j < 2; j++) {{\n{inner}\n        }}\n    }}"
    if rng.random() < .15:
        body = "    " + use(rng, sym, base) + ";\n" + body
    if rng.random() < .1:
        body += f"\n    __index_{sym} = 1;"
    pre = "    x = 0;\n" if rng.random() < .5 else ""
    src = f"extern {kind} {sym}[];\nextern {rng.choice(['u8', 's32'])} {rng.choice(['other', 'zz'])}[];\nvoid f(void)\n{{\n" + "\n".join(lines) + f"\n{pre}{body}\n}}\n"
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"loop_symbol_base_block.variants": args}
