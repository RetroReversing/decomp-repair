"""Generators for stepped_counter_addend_split: split counter step/shift with independent addend load."""
from . import common


def args(rng):
    name = rng.choice(["effect_tick", "func_80040000", "missing"])
    if rng.random() < 0.04:
        return [common.c_text(rng, 20), name]
    if rng.random() < 0.02:
        return [None, name]

    wide_t = rng.choice(["s32", "u32", "int", "unsigned int", "long"])
    res_t = rng.choice(["s32", "u16", "u8", "short", "char", "unsigned int"])
    decls = [f"    {wide_t} t;", f"    {res_t} h;", "    s32 base;"]

    place_mode = rng.choice(["ptr_hex", "ptr_char", "member", "dot"])
    if place_mode == "ptr_hex":
        place = "*(s32 *)(p + 0x34)"
    elif place_mode == "ptr_char":
        place = "*(s32 *)((u8 *)p + 52)"
    elif place_mode == "member":
        place = "p->step"
    else:
        place = "s.step"

    add_mode = rng.choice(["lit", "local", "disjoint_load", "overlap_load", "float_load", "member_diff", "octal_err", "unicode_zero_err", "huge_err"])
    if add_mode == "lit":
        addend = rng.choice(["4", "0x10"])
    elif add_mode == "local":
        addend = "base"
    elif add_mode == "disjoint_load":
        addend = "*(u16 *)(p + 0x3A)"
    elif add_mode == "overlap_load":
        addend = "*(u16 *)(p + 0x35)"
    elif add_mode == "float_load":
        addend = "*(f32 *)(p + 0x3A)"
    elif add_mode == "member_diff":
        addend = "p->len" if place_mode == "member" else "s.len"
    elif add_mode == "octal_err":
        addend = "*(u16 *)(p + 010)"
    elif add_mode == "unicode_zero_err":
        offset = rng.choice(["\u0660\u0662", "\uff10\uff12"])
        addend = f"*(u16 *)(p + {offset})"
    else:
        addend = "*(u16 *)(p + 0x" + "1" * 33 + ")"

    if rng.random() < 0.5:
        sum_expr = f"{addend} + (t >> 2)"
    else:
        sum_expr = f"(t >> 0x2) + {addend}"

    prev = rng.choice([
        "",
        "    prev = 1;",
        "    helper(p);",
        "    s32 prev;",
        "    if (flag) { return; }",
        "    lbl: prev = 2;",
    ])

    n_sites = rng.choice([1, 2, 4])
    blocks = []
    for i in range(n_sites):
        if i == 0 and prev:
            blocks.append(prev)
        blocks.append(f"    t = {place} + 1;\n    {place} = t;\n    h = {sum_expr};")

    after = rng.choice([
        "",
        "    t = 0;\n    use(t);",
        "    use(t);",
        "    if (flag) { t = 0; }",
        "    goto out;\n    t = 0;\nout:",
    ])

    hdr_struct = "struct Node { s32 step; s32 len; };\n"
    if rng.random() < 0.1:
        hdr_struct = "union Node { s32 step; s32 len; };\n"
    extra = "    volatile s32 v = 0;\n" if rng.random() < 0.08 else ""
    addr_take = "    use(&base);\n" if rng.random() < 0.1 else ""
    if rng.random() < 0.05:
        addr_take += "    use(&t);\n"

    fn_name = "effect_tick" if name == "missing" else name
    src = (
        hdr_struct
        + f"void {fn_name}(struct Node *p, struct Node s, s32 flag) {{\n"
        + "\n".join(decls)
        + "\n"
        + extra
        + addr_take
        + "\n".join(blocks)
        + "\n"
        + after
        + "\n    use(h);\n}\n"
    )
    return [src, name]


FUNCTIONS = {"stepped_counter_addend_split.variants": args}
