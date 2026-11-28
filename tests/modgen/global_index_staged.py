"""Generators for global_index_staged: stage global index before global pointer arithmetic."""
from . import common

NAMES = ["func_80001234", "draw_verts", "emit"]
EXT_SRC = (
    "extern Vtx *gVerts;\n"
    "extern struct Node *gNodes;\n"
    "extern s32 gVertCount;\n"
    "extern unsigned   int gExtra;\n"
)


def source(rng, name):
    in_hdr = rng.random() < 0.45
    lines = []
    if not in_hdr:
        lines.append(EXT_SRC)
    if rng.random() < 0.2:
        lines.append("extern u16 gVertCount;")  # duplicate updating kind
    lines.append(f"void {name}(s32 k) {{")
    if rng.random() < 0.08:
        lines.append("    s32 __repair_index;")
    n_stmts = rng.randint(2, 9)
    for j in range(n_stmts):
        idx = rng.choice(["gVertCount", "gExtra"])
        ptr = rng.choice(["gVerts", "gNodes"])
        kind = rng.random()
        if kind < 0.30:
            lines.append(f"    vtx = &{ptr}[{idx}];")
        elif kind < 0.50:
            lines.append(f"    vtx = {ptr} + {idx};")
        elif kind < 0.68:
            lines.append(f"    vtx = {idx} + {ptr};")
        elif kind < 0.78:
            lines.append(f"    vtx = (Vtx *){ptr} + {idx};")
        elif kind < 0.86:
            lines.append(f"    vtx = {ptr}[{idx}] + {idx};")
        elif kind < 0.92:
            lines.append(f"    {idx}++; vtx = {ptr} + {idx};")
        else:
            lines.append(rng.choice([
                f"    if (k) vtx = {ptr} + {idx};",
                f"    s32 x = {ptr}[{idx}];",
                f"    foo({ptr} + {idx});",
                f"    for (k = 0; k < {idx}; k++);",
                f"    vtx = {idx} + {ptr}[0];",
                f"    vtx = {ptr} * {idx};",
            ]))
    if rng.random() < 0.15:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    hdr = EXT_SRC if in_hdr else ""
    return "\n".join(lines) + "\n", hdr


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    src, hdr = source(rng, fn)
    a = [src, name]
    if rng.random() < 0.65:
        a.append(hdr if hdr else rng.choice(["", None]))
    return a


FUNCTIONS = {"global_index_staged.variants": args}
