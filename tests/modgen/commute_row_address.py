"""Generators for commute_row_address: commute bounded row offset or scoped slot base with 32-bit MIPS address."""
from . import common

NAMES = ["func_80001000", "lookup_row", "f"]
BASE_HDR = "typedef unsigned char u8;\ntypedef unsigned int u32;\ntypedef signed int s32;\n"


def source(rng, name):
    lines = []
    if rng.random() < 0.06:
        lines.append(rng.choice(["#include \"x.h\"", "#define u8 int", "#define offset 1"]))
    if rng.random() < 0.40:
        if rng.random() < 0.12:
            lines.append("#if X\nextern unsigned char input[];\n#endif")
        else:
            lines.append("extern unsigned char input[];")
        lines.append("extern char table[];")
        lines.append(f"void {name}(int position) {{")
        lines.append("    __typeof__(*input + 0) index;")
        lines.append("    s32 *row;")
        lines.append("    index = *(input + position);")
        if rng.random() < 0.08:
            lines.append("    index = position;")
        if rng.random() < 0.7:
            lines.append("    { __typeof__(table + 0) base; do { base = table; } while (0); row = base + (index * 4); }")
        else:
            lines.append("    { __typeof__(table + 0) base; base = table; row = base + (index * 4); }")
        lines.append("    use(row);")
        lines.append("}")
        return "\n".join(lines) + "\n"

    lines.append(f"void {name}(void) {{")
    n_sites = rng.randint(1, 3)
    for k in range(n_sites):
        idx_ty = rng.choice(["u8", "u32", "u8", "s32"])
        stride = rng.choice(["0x110", "16", "0x20", "010", "0x1000000", "8421504", "0x00000000000000010", "0x1" + "0" * 35])
        if rng.random() < 0.02:
            stride = "1" + "0" * 4305
        lines.append(f"    {idx_ty} index{k};")
        lines.append(f"    s32 offset{k};")
        lines.append(f"    u8 *base{k};")
        lines.append(f"    u8 *row{k};")
        if rng.random() < 0.06:
            lines.append(f"    {{ int *base{k}; use(base{k}); }}")
        lines.append(f"    offset{k} = index{k} * {stride};")
        if rng.random() < 0.06:
            lines.append(f"    if (index{k})\n    row{k} = base{k} + offset{k};")
        else:
            lines.append(f"    row{k} = base{k} + offset{k};")
    if rng.random() < 0.06:
        lines.append(rng.choice(["    volatile u8 v;", "    typedef int u32;", "    int u8;"]))
    if rng.random() < 0.08:
        lines.append("    " + common.c_text(rng, 2).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    a = [source(rng, fn), name]
    r = rng.random()
    if r < 0.08:
        return a
    hdr = rng.choice([BASE_HDR, BASE_HDR, BASE_HDR, "", None])
    a.append(hdr)
    if r < 0.16:
        return a
    fl = rng.choice([
        ["-mgp32", "-O1"],
        ["-mgp32", "-mabi=32"],
        ["-mgp32", "-mabi=o32"],
        "-mgp32 -O2",
        ["-mgp32", "-DX=1"],
        ["-mgp32", "-mgp64"],
        ["-mgp32", "-mabi=64"],
        ["-O2"],
        [None, "-O2"],
        [None, "-mgp32"],
        ["-mgp32", "-DX=1", None],
        None,
    ])
    a.append(fl)
    return a


FUNCTIONS = {"commute_row_address.variants": args}
