"""Generators for loop_table_local (tests/module_diff.py)."""

NAMES = ["draw", "func_80009000", "walk"]


def source(rng, name):
    in_hdr = rng.random() < 0.3
    arrs = rng.sample(["Lines", "Table", "Items", "Msgs"], rng.randint(1, 3))
    decls = [f"extern u8 *{a}[];" for a in arrs]
    src_decls = [] if in_hdr else decls
    hdr = "\n".join(decls) + ("\n/* table */\n" if rng.random() < 0.2 else "\n") if in_hdr else ""
    pre_use = f"    g({arrs[0]}[n]);\n" if rng.random() < 0.3 else ""
    shadow = f"    u8 {arrs[0]}[4];\n" if rng.random() < 0.08 else ""
    collision = "    s32 table;\n" if rng.random() < 0.2 else ""
    loop_kind = rng.choice(["while", "for", "do", "goto", "tight"])
    idx1 = rng.choice(["i", "n + 1", "0"])
    idx2 = rng.choice(["0", "0x4", "i"])
    uses = "\n".join(f"        draw_item({a}[{idx1}]);\n        use_item({a}[{idx2}]);" for a in arrs)
    if rng.random() < 0.12:
        uses += f"\n        sort({arrs[0]});"
    if loop_kind == "while":
        lp = f"    while (i < n) {{\n{uses}\n        i++;\n    }}"
    elif loop_kind == "for":
        lp = f"    for (i = 0; i < n; i++) {{\n{uses}\n    }}"
    elif loop_kind == "do":
        lp = f"    do {{\n{uses}\n        i++;\n    }} while (i < n);"
    elif loop_kind == "goto":
        lp = f"    loop:\n{uses}\n    i++;\n    if (i < n) {{ goto loop; }}"
    else:
        lp = f"while (i < n) {{\n{uses}\n        i++;\n    }}"
    semi_break = "    x = 1\n" if rng.random() < 0.06 else ""
    join = "" if loop_kind == "tight" else "\n"
    src = ("\n".join(src_decls) + ("\n" if src_decls else "")
           + f"void {name}(s32 n) {{\n    s32 i;\n{collision}{shadow}{pre_use}{semi_break}{join}{lp}\n}}\n")
    return src, in_hdr, hdr


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    src, in_hdr, hdr = source(rng, fn)
    r = rng.random()
    if r < 0.25 and not in_hdr:
        return [src, name]
    if r < 0.30 and not in_hdr:
        return [src, name, None]
    return [src, name, hdr]


FUNCTIONS = {"loop_table_local.variants": args}
