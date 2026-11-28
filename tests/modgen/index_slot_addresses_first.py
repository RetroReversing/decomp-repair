"""Generators for index_slot_addresses_first (tests/module_diff.py)."""

NAMES = ["emit", "func_8000D000", "tri"]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    tbl = rng.choice(["indices", "tbl"])
    kind = rng.choice(["const struct Vtx", "unsigned int", "u16", "s32"])
    pre_slot = rng.choice(["", "    u16 *slot0;\n    u16 *slot2;\n", "    u16 *slot\u0660\u0661;\n"])
    if rng.random() < 0.02:
        pre_slot = "    u16 *slot9999999999999999999999999999999999999999;\n" 
    n_runs = rng.choice([1, 1, 2, 5])
    run_len = rng.choice([2, 3, 4, 5])
    nl = rng.choice(["\n", "\r\n"])
    decls = [f"    {kind} *{tbl};", "    s32 a, b, c, d, e;"]
    if pre_slot:
        decls.append(pre_slot.rstrip("\n"))
    if rng.random() < 0.12:
        decls.append("    take(&a);")
    blocks = []
    targets = ["a", "b", "c", "d", "e"]
    for r in range(n_runs):
        lines = []
        for k in range(run_len):
            tgt = targets[k]
            rhs = rng.choice([
                f"&verts[{tbl}[i{k}]]",
                f"&verts[{tbl}[i{k}]]",
                f"{tbl}[i{k}] + sizeof(s32)",
                f"{tbl}[i{k}]->x" if rng.random() < 0.15 else f"&verts[{tbl}[i{k}]]",
                f"g({tbl}[i{k}])" if rng.random() < 0.1 else f"&verts[{tbl}[i{k}]]",
            ])
            if k == 1 and rng.random() < 0.1:
                rhs = f"{tbl}[i{k}]++"
            lines.append(f"    {tgt} = {rhs};")
        blocks.append(nl.join(lines))
    disq = rng.choice(["", "", "    #pragma x\n", "    volatile s32 v;\n"])
    src = f"void {fn}(s32 i0, s32 i1, s32 i2, s32 i3, s32 i4) {{{nl}" + nl.join(decls) + nl + disq + (nl + "    work();" + nl).join(blocks) + f"{nl}}}{nl}"
    return [src, name]


FUNCTIONS = {"index_slot_addresses_first.variants": args}
