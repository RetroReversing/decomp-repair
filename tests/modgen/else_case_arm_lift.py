"""Generators for else_case_arm_lift (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80013000", "spawn"]


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20)
    if rng.random() < 0.14:
        return (
            "/* é */\n"
            f"void {name}(int m, int c) {{\n"
            "    switch (m) {\n"
            "        case 4: case 8:\n"
            "            if (c == 5) { p->t = 1; } else {\n"
            "        case 1: case 6:\n"
            "                cnt++;\n"
            "            }\n"
            "            break;\n"
            "        case 9:\n"
            "            if (c == 7) { p->t = 2; } else {\n"
            "        case 2: case 3:\n"
            "                cnt += 2;\n"
            "            }\n"
            "            break;\n"
            "        case 10: case 11:\n"
            "            other++;\n"
            "            break;\n"
            "    }\n"
            "}\n"
        )

    mode = rng.choice(["ok_others", "ok_no_others", "ok_no_fence"] * 3 + [
        "no_brace", "unclosed_fn", "no_break_after",
        "empty_inside", "barred_decl", "break_inside", "no_owner",
        "else_if_owner", "outer_if", "no_switch", "unclosed_switch",
        "unclosed_switch_paren", "earlier_switch",
        "no_first_case", "24_labels", "25_labels", "25_plain_run",
        "plain_with_brace", "plain_no_end",
    ])
    if mode == "no_brace":
        return f"void {name}(int m);\n"
    if mode == "unclosed_fn":
        return f"void {name}(int m) {{\n    switch (m) {{\n"

    n_labels = 24 if mode == "24_labels" else (25 if mode == "25_labels" else 3)
    cases_lbls = " ".join(f"case {k + 1}:" for k in range(n_labels))
    after = "" if mode == "no_break_after" else "            break;\n"
    if mode == "empty_inside":
        inside = ""
    elif mode == "barred_decl":
        inside = "                int tmp;\n                cnt++;\n"
    elif mode == "break_inside":
        inside = "                cnt++;\n                break;\n"
    else:
        inside = "                cnt++;\n"

    if mode == "no_owner":
        if_hdr = "            while (1) { p->t = 1; } else {\n"
    elif mode == "else_if_owner":
        if_hdr = "            if (c == 1) { a = 1; } else if (c == 5) {\n                p->t = 1;\n            } else {\n"
    else:
        if_hdr = "            if (c == 5) {\n                p->t = 1;\n            } else {\n"

    nested = f"{if_hdr}        {cases_lbls}\n{inside}            }}\n{after}"
    if mode == "outer_if":
        nested = f"            if (outer) {{\n{nested}            }}\n"

    if mode == "ok_others":
        extra_arm = "        case 20: case 21:\n            other++;\n            break;\n"
    elif mode == "25_plain_run":
        lbls25 = " ".join(f"case {30 + k}:" for k in range(25))
        extra_arm = f"        {lbls25}\n            other++;\n            break;\n"
    elif mode == "plain_with_brace":
        extra_arm = "        case 20: case 21:\n            { other++; }\n            break;\n"
    elif mode == "plain_no_end":
        extra_arm = "        case 20: case 21:\n            other++;\n"
    else:
        extra_arm = ""

    end_arm = (
        ""
        if mode == "plain_no_end"
        else ("        case 99:\n            tail++;\n" if mode == "ok_no_fence" else "        case 99:\n            return;\n")
    )
    first_arm = "" if mode == "no_first_case" else "        case 4: case 8:\n"

    if mode == "no_switch":
        return f"/* é */\nvoid {name}(int c) {{\n{nested}}}\n"
    if mode == "unclosed_switch_paren":
        return (
            f"/* é */\nvoid {name}(int m, int c) {{\n"
            f"    switch (m\n{nested}}}\n"
        )
    prefix_sw = "    switch (c) { case 0: break; }\n" if mode == "earlier_switch" else ""
    sw_end = "" if mode == "unclosed_switch" else "    }\n"
    return (
        "/* é */\n"
        f"void {name}(int m, int c, int outer) {{\n"
        f"{prefix_sw}"
        "    switch (m) {\n"
        f"{first_arm}{nested}{extra_arm}{end_arm}"
        f"{sw_end}"
        "}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"else_case_arm_lift.variants": args}
