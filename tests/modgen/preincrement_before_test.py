"""Generators for preincrement_before_test (tests/module_diff.py)."""
from . import common

NAMES = ["scan", "func_80009000", "pool_step"]
PERTURB = [None] * 10 + [
    "predec", "compound_add", "compound_sub", "mirrored_inc", "mirrored_sub", "member_arrow",
    "member_dot", "masked_and", "double_paren_compound", "inline_if", "two_sites", "many",
    "and_rhs", "call_lhs", "cast_prefix", "same_var_cmp", "same_var_mirrored", "arr_call",
    "else_if", "volatile_local", "volatile_global", "asm_body", "pp_body", "unclosed_if",
    "missing", "comment",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    cond = "++k >= 501"
    if p == "predec":
        cond = "--k == 0"
    elif p == "compound_add":
        cond = "(k += 4) > 501"
    elif p == "compound_sub":
        cond = "(k -= 2) != limit"
    elif p == "mirrored_inc":
        cond = "501 <= ++k"
    elif p == "mirrored_sub":
        cond = "limit != (k -= 2)"
    elif p == "member_arrow":
        cond = "++node->count >= 3"
    elif p == "member_dot":
        cond = "++info.count < 10"
    elif p == "masked_and":
        cond = "(++k & 3) == 0 && ready(k)"
    elif p == "double_paren_compound":
        cond = "( (k += 4) ) > 501"
    elif p == "and_rhs":
        cond = "ready && ++k >= 501"
    elif p == "call_lhs":
        cond = "check() < ++k"
    elif p == "cast_prefix":
        cond = "(u8) ++k >= 5"
    elif p == "same_var_cmp":
        cond = "++k >= k"
    elif p == "same_var_mirrored":
        cond = "k < ++k"
    elif p == "arr_call":
        cond = "++table[next()] >= 5"
    elif p == "comment":
        cond = "++k /* c */ >= 501"

    decl = "    volatile u16 k;\n" if p == "volatile_local" else "    u16 k;\n"
    pre = "volatile int node;\n" if p == "volatile_global" else ""
    extra = ""
    if p == "asm_body":
        extra = "    asm(\"nop\");\n"
    elif p == "pp_body":
        extra = "#if 1\n    use();\n#endif\n"

    if p == "unclosed_if":
        return f"void {name}(Node *node) {{\n{decl}    if (++k >= 501 {{\n    }}\n}}\n"
    if p == "else_if":
        if_stmt = f"        if (k) {{\n        }} else if ({cond}) {{\n            break;\n        }}"
    elif p == "inline_if":
        if_stmt = f"        x = 1; if ({cond}) {{\n            break;\n        }}"
    elif p == "many":
        if_stmt = "\n".join(f"        if ({cond}) {{ break; }}" for _ in range(10))
    else:
        if_stmt = f"        if ({cond}) {{\n            break;\n        }}"

    tail = "    if (--k) {\n        use(k);\n    }\n" if p == "two_sites" else "    use(k);\n"
    return (
        f"{pre}void {name}(Node *node, int limit) {{\n"
        f"{decl}"
        f"    k = 0;\n"
        f"{extra}"
        f"    while (node->life != 0) {{\n"
        f"        node++;\n"
        f"{if_stmt}\n"
        f"    }}\n"
        f"{tail}"
        f"}}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"preincrement_before_test.variants": args}
