"""Generators for constant_element_pointer: hoist repeated constant-index member reads into element pointers."""
from . import common


def args(rng):
    name = rng.choice(["menu_draw", "func_80020000", "missing"])
    if rng.random() < 0.04:
        return [common.c_text(rng, 20), name]

    decl_mode = rng.choice(["param", "local", "global_src", "global_hdr", "conflict", "shadow", "nonptr"])
    param_str = "s32 n"
    local_decls = ["    s32 i;"]
    src_pre = ["struct Box { s32 x; s32 y; s32 w; };"]
    hdr = ""

    if decl_mode == "param":
        param_str = "Item *items, struct Box *boxes, s32 n"
    elif decl_mode == "local":
        local_decls.append("    Item *items;")
        local_decls.append("    static const struct Box boxes[4];")
    elif decl_mode == "global_src":
        src_pre.append("extern Item *items;")
        src_pre.append("struct Box boxes[8];")
    elif decl_mode == "global_hdr":
        hdr = "extern Item *items;\nextern struct Box boxes[8];\n"
    elif decl_mode == "conflict":
        src_pre.append("Item *items;\nOther *items;")
    elif decl_mode == "shadow":
        src_pre.append("extern Item *items;")
        local_decls.append("    s32 a, items;")
    else:
        local_decls.append("    Item items;")
        local_decls.append("    struct Box *boxes[];")

    if rng.random() < 0.15:
        src_pre.append("void helper(void) {\n    Other *items;\n    items = 0;\n}")
    if rng.random() < 0.15:
        src_pre.append("#define skip_macro(a, b) draw(a, b)")
    if rng.random() < 0.15:
        local_decls.append("    s32 element = 0;\n    s32 element2 = 1;")

    if rng.random() < 0.03:
        huge_idx = "0x1" + "0" * 33
        stmts = [f"    draw(items[{huge_idx}].x, items[{huge_idx}].y);"]
    else:
        pool = [
            "draw(items[2].x, items[0x2].y, items[2].w);",
            "draw(items[0].x, items[0x0].y);",
            "paint(boxes[1].x, boxes[1].y, sizeof(boxes[1].w));",
            "paint(items[3].x, items[4].x);",
            "skip_macro(items[2].x, items[2].y);",
            "unsafe(items[2].x++, items[2].y);",
            "unsafe2(a = items[2].x, items[2].y);",
            "unsafe3(helper(items[2].x), items[2].y);",
            "if (items[2].x) { return; }",
            "draw(boxes[5].x, boxes[5].y, items[6].x, items[6].y, items[7].x, items[7].y);",
        ]
        n_stmts = rng.choice([0, 1, 2, 3, 5])
        stmts = [f"    {rng.choice(pool)}" for _ in range(n_stmts)]

    extra = ""
    if rng.random() < 0.08:
        extra = rng.choice(["    volatile s32 v = 0;\n", '    asm("nop");\n', "    #pragma foo\n"])

    fn_name = "menu_draw" if name == "missing" else name
    src = "\n".join(src_pre) + f"\nvoid {fn_name}({param_str}) {{\n" + "\n".join(local_decls) + "\n" + extra + "\n".join(stmts) + "\n}\n"

    r = rng.random()
    if r < 0.03:
        return [src, name, None]
    if r < 0.25:
        return [src, name]
    return [src, name, hdr]


FUNCTIONS = {"constant_element_pointer.variants": args}
