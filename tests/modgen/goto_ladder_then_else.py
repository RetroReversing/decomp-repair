"""Generators for goto_ladder_then_else (tests/module_diff.py)."""
from . import common  # noqa: F401

NAMES = ["update_entities", "func_80019000", "state_ladder"]
PERTURB = [None] * 10 + [
    "pure_goto", "non_numeric_val", "read_after_join", "negate_none_ident",
    "negate_none_and", "negate_unwrapped", "default_label_skipped", "extra_goto",
    "else_before_guard", "else_before_holder", "stmt_between_guards", "mismatched_v",
    "label_in_run", "goto_in_run", "case_in_run", "decl_in_run", "missing_else",
    "unclosed_else", "many_ladders", "comment_eq_semi_in_head", "missing",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"

    if p == "many_ladders":
        def one(k):
            return (
                f"    if (s == {k * 3 + 1}) {{ mode{k} = 1; goto L{k}; }}\n"
                f"    if (s == {k * 3 + 2}) {{ mode{k} = 2; goto L{k}; }}\n"
                f"    if (s != {k * 3 + 3}) {{\n"
                f"        mode{k} = 0;\n"
                f"    L{k}:\n"
                f"        draw(obj, mode{k});\n"
                f"    }} else {{\n"
                f"        draw(obj, 9);\n"
                f"    }}\n"
            )
        decls = "".join(f"    s32 mode{k};\n" for k in range(3))
        return f"void {name}(int s, void *obj) {{\n{decls}{one(0)}{one(1)}{one(2)}}}\n"

    lbl = "default" if p == "default_label_skipped" else "block_58"
    if p == "pure_goto":
        decl = ""
        g1 = f"    if (state == 3) {{ goto {lbl}; }}\n"
        g2 = f"    if (state == 2) {{ goto {lbl}; }}\n"
        head = ""
        run_body = "        draw(obj, 1);\n"
    else:
        decl = "    s32 mode;\n"
        k1 = "expr()" if p == "non_numeric_val" else "1"
        v2 = "other" if p == "mismatched_v" else "mode"
        g1 = f"    if (state == 3) {{ mode = {k1}; goto {lbl}; }}\n"
        g2 = f"    if (state == 2) {{ {v2} = 1; goto {lbl}; }}\n"
        head = "        /* a = 1; */\n        mode = 0;\n" if p == "comment_eq_semi_in_head" else "        mode = 0;\n"
        run_body = "        draw(obj, mode);\n"

    if p == "else_before_guard":
        g1 = f"    if (state == 4) {{ nop(); }} else {g1.lstrip()}"
    elif p == "stmt_between_guards":
        g1 = g1 + "    nop();\n"

    last_cond = "state != 1"
    if p == "negate_none_ident":
        last_cond = "state"
    elif p == "negate_none_and":
        last_cond = "state && ready"
    elif p == "negate_unwrapped":
        last_cond = "!(state < 1)"

    holder_pre = "    if (state == 9) { nop(); } else " if p == "else_before_holder" else "    "

    if p == "label_in_run":
        run_body += "    inner_lbl:\n        nop();\n"
    elif p == "goto_in_run":
        run_body += "        goto done;\n"
    elif p == "case_in_run":
        run_body += "        switch (state) { case 0: break; }\n"
    elif p == "decl_in_run":
        run_body = "        int tmp = 1;\n" + run_body

    if p == "missing_else":
        else_part = "\n"
    elif p == "unclosed_else":
        else_part = " else {\n        draw(obj, 1);\n"
    else:
        else_part = " else {\n        draw(obj, 1);\n        attach(obj);\n    }\n"

    extra = ""
    if p == "read_after_join":
        extra = "    use(mode);\n"
    elif p == "extra_goto":
        extra = f"    if (extra) goto {lbl};\n"

    return (
        f"void {name}(int state, int ready, int extra, void *obj) {{\n"
        f"{decl}{g1}{g2}"
        f"{holder_pre}if ({last_cond}) {{\n"
        f"{head}    {lbl}:\n"
        f"{run_body}"
        f"    }}{else_part}"
        f"{extra}"
        f"done:\n    return;\n"
        f"}}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"goto_ladder_then_else.variants": args}
