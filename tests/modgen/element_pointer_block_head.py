"""Generators for element_pointer_block_head (tests/module_diff.py): hoist element pointer to block head."""
from . import common

NAMES = ["emit_tris", "func_80005000", "missing"]


def variants(rng):
    fn = rng.choice(NAMES)
    if rng.random() < 0.04:
        return [common.c_text(rng, 12), fn]

    n_blocks = rng.randint(1, 5) if rng.random() < 0.2 else rng.randint(1, 3)
    decls = ["    s32 i;", "    s32 j = 0;", "    s32 c;"]
    if rng.random() < 0.2:
        decls.append("    s32 element = 0;")
    if rng.random() < 0.15:
        decls.append("    s32 element2 = 0;")
    ptr_type = rng.choice(["struct Item", "const struct Item", "unsigned short", "Vtx"])
    params = [f"{ptr_type} *out", f"{ptr_type} *out2", "s32 count"]
    if rng.random() < 0.25:
        params.append("s32 idx_p")
    idx_choices = ["i", "j", "idx_p"] if "s32 idx_p" in params else ["i", "j"]

    blocks = []
    for b in range(n_blocks):
        base = "out" if b % 2 == 0 else "out2"
        idx = rng.choice(idx_choices)
        n_stores = rng.choice([2, 3, 4])
        inner = []
        if rng.random() < 0.5:
            inner.append("        s32 tmp = 1;")
        ex = rng.choice(["", "        if (c) break;", "        if (c) { return; }", "        if (c) goto done;", "        if (c) break; else c = 0;"])
        if ex:
            inner.append(ex)
        if rng.random() < 0.12:
            inner.append(f"        {idx}++;")
        if rng.random() < 0.12:
            inner.append("        lbl: c = 1;")
        if rng.random() < 0.1:
            inner.append("        case 1: c = 2;")
        for s_idx in range(n_stores):
            sp = "  " if rng.random() < 0.3 else ""
            if s_idx == 1 and rng.random() < 0.15:
                inner.append(f"        if (c) {{ {base}[{idx}].{sp}f{s_idx} = 1; }}")
            else:
                inner.append(f"        {base}[{idx}].{sp}f{s_idx} = {s_idx};")
        if b == 0 and rng.random() < 0.1:
            # Single-line block
            blocks.append(f"    if (count) {{ {base}[{idx}].x = 1; {base}[{idx}].y = 2; {base}[{idx}].z = 3; }}")
        else:
            blocks.append("    for (i = 0; i < count; i++) {\n" + "\n".join(inner) + "\n    }")

    if rng.random() < 0.1:
        blocks.append("    out += 1;")
    if rng.random() < 0.1:
        blocks.append(rng.choice(["    take(&out);", "    take(&i);", "    use(&out[i]);"]))
    if rng.random() < 0.1:
        blocks.append(rng.choice(["    asm(\"nop\");", "    volatile s32 v;", "    #pragma foo"]))

    def_name = "emit_tris" if fn == "missing" else fn
    src = f"void {def_name}(" + ", ".join(params) + ") {\n" + "\n".join(decls) + "\n" + "\n".join(blocks) + "\n    done: return;\n}\n"
    return [src, fn]


FUNCTIONS = {"element_pointer_block_head.variants": variants}
