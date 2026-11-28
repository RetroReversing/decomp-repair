"""Generators for bias_advance_in_place (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80012000", "hud_bar"]


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20)
    if rng.random() < 0.14:
        uses = "".join(f"    draw(v + {60 + k});\n    draw2(v + {60 + k});\n" for k in range(5))
        return f"/* é */\nvoid {name}(int a) {{\n    s32 v;\n    v = a;\n{uses}}}\n"

    ty = rng.choice(["u32", "s32", "int", "unsigned int", "long", "unsigned long"])
    mode = rng.choice(["ok"] * 6 + ["past_use"] * 4 + [
        "goto_body", "dup_word", "addr_local", "two_writes", "pre_inc",
        "outside_block", "nested_write", "compound_write",
        "no_semi_last", "keyword_stmt", "unbalanced_paren", "not_own_line",
        "past_same", "past_undeclared", "past_narrow", "past_ptr_expr",
        "past_global", "past_addr_dest", "past_no_follow_ident", "past_nxt_keyword",
        "past_dest_used", "past_no_plus", "past_next_not_own_line",
    ])
    pp = "    goto done;\n" if mode == "goto_body" else ""
    dup = "    { s32 v; }\n" if mode == "dup_word" else ""
    addr = "    use(&v);\n" if mode == "addr_local" else ""
    dest_decl = (
        ""
        if mode == "past_undeclared"
        else ("    u8 rest;\n" if mode == "past_narrow" else "    s32 rest;\n")
    )
    if mode == "pre_inc":
        w = "    ++v;\n"
    elif mode == "nested_write":
        w = "    if (a) { v = a; }\n"
    elif mode == "compound_write":
        w = "    v += 1;\n"
    else:
        w = "    v = a;\n"
    w2 = "    v = a + 1;\n" if mode == "two_writes" else ""
    dest_addr = "    use(&rest);\n" if mode == "past_addr_dest" else ""
    if mode == "past_same":
        stmt = "    v = 50 - v;\n"
    elif mode == "past_ptr_expr":
        stmt = "    rest = p->x - v;\n"
    elif mode == "past_global":
        stmt = "    rest = GLOBAL_X - v;\n"
    elif mode == "keyword_stmt":
        stmt = "    return v;\n"
    elif mode == "unbalanced_paren":
        stmt = "    rest = (50 - v;\n"
    elif mode == "not_own_line":
        stmt = "    rest = 50 - v; x = 1;\n"
    elif mode == "past_use" or mode.startswith("past_"):
        stmt = "    rest = 50 - v;\n"
    else:
        stmt = "    other = v;\n"

    nxt = "    draw(v + 60, v + 60);\n"
    if mode == "past_dest_used":
        nxt = "    draw(rest, v + 60);\n"
    elif mode == "past_no_plus":
        nxt = "    draw(v, 60);\n"
    elif mode == "past_next_not_own_line":
        nxt = "    draw(v + 60); x = 1;\n"
    elif mode == "past_no_follow_ident":
        nxt = "    (void)draw(v + 60);\n"
    elif mode == "past_nxt_keyword":
        nxt = "    if (v + 60) { x = 1; }\n    draw2(v + 60);\n"

    if mode == "ok":
        tail = "    draw(v + 60);\n    draw(v + 60);\n    draw(v + 120);\n"
    elif mode == "past_use":
        tail = f"{nxt}    draw2(v + 60);\n"
    elif mode == "no_semi_last":
        tail = "    use(v)\n    if (v + 60) {}\n"
    else:
        tail = nxt

    if mode == "outside_block":
        end_blk = "    if (a) {\n" + w + "    }\n    use(v + 60);\n"
        return f"/* é */\nvoid {name}(int a, int x) {{\n    {ty} v;\n{end_blk}}}\n"

    if mode == "past_next_not_own_line" and rng.random() < 0.5:
        return (
            f"/* é */\nvoid {name}(int a, int x) {{\n"
            f"    {ty} v;\n{dest_decl}{w}    rest = 50 - v;\n    draw(v + 60);"
        )
    return (
        f"/* é */\nvoid {name}(int a, int x, int other, P *p) {{\n"
        f"    {ty} v;\n{dest_decl}{pp}{dup}{w}{w2}{addr}{dest_addr}{stmt}{tail}}}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"bias_advance_in_place.variants": args}
