"""Generators for continue_step_guard (tests/module_diff.py)."""
from . import common  # noqa: F401

NAMES = ["menu_loop", "func_80015000", "walk_items"]
PERTURB = [None] * 10 + [
    "eq_flip", "neq_flip", "negated_group", "negated_ident", "ident_cond",
    "unbalanced_eq_parens", "bare_continue", "for_loop", "do_while_loop",
    "nested_loop_continue", "unbraced_step", "not_a_step", "quote_in_step",
    "quote_in_tail", "else_after_skip", "unbraced_prev", "unbalanced_before",
    "missing_foot_step", "declares_single", "declares_comma", "empty_rest",
    "pp_in_fn", "asm_in_fn", "continue_in_comment", "missing", "many",
    "unicode_ident",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    if p == "unicode_ident":
        return (
            f"void {name}(int n) {{\n"
            f"    int café = 0;\n"
            f"    while (café < n) {{\n"
            f"        if (café == 3) {{\n"
            f"            café++;\n"
            f"            continue;\n"
            f"        }}\n"
            f"        draw(café);\n"
            f"        café++;\n"
            f"    }}\n"
            f"}}\n"
        )
    if p == "continue_in_comment":
        return f"void {name}(int n) {{\n    /* continue */\n    while (n > 0) {{ n--; }}\n}}\n"
    if p == "pp_in_fn":
        return f"void {name}(int n) {{\n#if 1\n    while (n > 0) {{\n        if (n == 1) continue;\n        draw(n);\n    }}\n#endif\n}}\n"
    if p == "asm_in_fn":
        return f"void {name}(int n) {{\n    asm(\"nop\");\n    while (n > 0) {{\n        if (n == 1) continue;\n        draw(n);\n    }}\n}}\n"

    cond = "mode == 7 && i == 1"
    if p == "eq_flip":
        cond = "mode == 7"
    elif p == "neq_flip":
        cond = "mode != 7"
    elif p == "negated_group":
        cond = "!(a < b)"
    elif p == "negated_ident":
        cond = "!flag"
    elif p == "ident_cond":
        cond = "flag"
    elif p == "unbalanced_eq_parens":
        cond = "(a == 1) && (b == 2)"

    step = "i++;\n            "
    foot = "        i++;\n"
    if p == "bare_continue":
        step = ""
        foot = ""
    elif p == "not_a_step":
        step = "if (x) i++;\n            "
    elif p == "quote_in_step":
        step = 'log("x"); i++;\n            '
    elif p == "quote_in_tail":
        foot = '        log("x"); i++;\n'
    elif p == "missing_foot_step":
        foot = "        j++;\n"

    if p == "unbraced_step":
        if_stmt = f"        if ({cond}) i++; continue;\n"
    elif p == "bare_continue":
        if_stmt = f"        if ({cond}) continue;\n"
    else:
        if_stmt = f"        if ({cond}) {{\n            {step}continue;\n        }}\n"

    if p == "else_after_skip":
        if_stmt = f"        if ({cond}) {{\n            i++;\n            continue;\n        }} else {{ nop(); }}\n"
    elif p == "unbraced_prev":
        if_stmt = "        if (ready)\n" + if_stmt
    elif p == "unbalanced_before":
        if_stmt = "        {\n" + if_stmt

    rest = "        draw(list[i]);\n"
    if p == "declares_single":
        rest = "        int i = 0;\n        draw(i);\n"
    elif p == "declares_comma":
        rest = "        int x, i = 0;\n        draw(i);\n"
    elif p == "empty_rest":
        rest = ""
    elif p == "nested_loop_continue":
        rest = "        while (sub()) { if (q) continue; }\n        draw(list[i]);\n"

    body = f"{if_stmt}{rest}{foot}"
    if p == "for_loop":
        loop = f"    for (i = 0; i < n; ) {{\n{body}    }}\n"
    elif p == "do_while_loop":
        loop = f"    do {{\n{body}    }} while (more(list[i]));\n"
    elif p == "many":
        loop = "\n".join(
            f"    while (more(i)) {{\n        if (mode == {k}) {{\n            i++;\n            continue;\n        }}\n        draw(i);\n        i++;\n    }}"
            for k in range(6)
        ) + "\n"
    else:
        loop = f"    while (more(list[i])) {{\n{body}    }}\n"

    return f"void {name}(int n, int mode, int flag, int a, int b) {{\n    int i = 0;\n{loop}}}\n"


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"continue_step_guard.variants": args}
