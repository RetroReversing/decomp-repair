"""Generators for global_guard_load_early (tests/module_diff.py)."""

NAMES = ["update", "func_80008000", "tick"]


def source(rng, name):
    in_hdr = rng.random() < 0.35
    decl_kind = rng.choice(["extern s32 sBusy;", "extern unsigned int sBusy;", "extern Node *sBusy;",
                            "extern Node **sBusy;", "extern volatile s32 sBusy;", "extern s32 sBusy[];", ""])
    pre = "extern s32 sState;\nextern s32 sDirty;\n" + ("" if in_hdr else (decl_kind + "\n"))
    n_ifs = rng.randint(1, 7)
    blocks = []
    for k in range(n_ifs):
        n_stores = rng.randint(0, 3)
        stores = []
        for s_idx in range(n_stores):
            if rng.random() < 0.15:
                stores.append(rng.choice(["            sDirty = next();", "            *cursor = 1;",
                                          "            table[0] = 1;", "            sBusy = 1;",
                                          "            p->field = 1;"]))
            else:
                tgt = "sState" if s_idx % 2 == 0 else "sDirty"
                op = rng.choice(["=", "+=", "|="])
                stores.append(f"            {tgt} {op} {k + 1};")
        cond = rng.choice(["sBusy == 0", "!sBusy && ready()", "sBusy <= -1L", "sBusy != NULL",
                           "sBusy || x", "sBusy == 0x10", "sBusy + 1 == 0"])
        blocks.append("\n".join(stores) + f"\n            if ({cond}) {{\n                reload();\n            }}")
    if rng.random() < 0.02:
        extra = "".join(f"    s32 staged_global{n};\n" for n in range(100))
    elif rng.random() < 0.12:
        extra = "    s32 staged_global0;\n"
    else:
        extra = ""
    body = f"{extra}    while (running()) {{\n        if (sState == 6) {{\n" + "\n".join(blocks) + "\n        }\n    }"
    return f"{pre}void {name}(void) {{\n{body}\n}}\n", in_hdr, decl_kind


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    src, in_hdr, decl_kind = source(rng, fn)
    r = rng.random()
    if r < 0.25 and not in_hdr:
        return [src, name]
    if r < 0.30:
        return [src, name, None]
    hdr = decl_kind if in_hdr else rng.choice(["", "extern s32 sBusy;\n"])
    return [src, name, hdr]


FUNCTIONS = {"global_guard_load_early.variants": args}
