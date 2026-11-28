"""Generators for break_as_return (tests/module_diff.py)."""
from . import common  # noqa: F401

NAMES = ["setup_ctrl", "func_80017000", "find_entry"]
PERTURB = [None] * 10 + [
    "while_loop", "do_while_loop", "bare_return", "void_end", "void_end_extra_stmt",
    "member_arrow", "array_idx", "cast_ptr", "addr_global", "neg_num", "hex_ul",
    "multi_site", "many_loops", "nested_switch", "nested_loop", "bare_inner_loop",
    "declares_val", "mismatch_ret", "outer_switch", "unclosed_paren",
    "do_missing_while", "cpp_marker", "dedup_identical", "missing",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    if p == "cpp_marker":
        return f"void {name}(void) {{ Foo::bar(); }}\n"
    if p == "unclosed_paren":
        return f"int {name}(int n) {{\n    for (i = 0; i < n {{\n        break;\n    }}\n    return 0;\n}}\n"
    if p == "do_missing_while":
        return f"int {name}(int n) {{\n    do {{\n        if (n) break;\n    }}\n    return 0;\n}}\n"
    if p == "outer_switch":
        return f"int {name}(int n) {{\n    switch (n) {{\n    case 1:\n        break;\n    }}\n    return 0;\n}}\n"

    ret_ty = "int"
    ret_expr = "count"
    if p == "bare_return":
        ret_ty = "void"
        ret_expr = ""
    elif p == "void_end":
        ret_ty = "void"
        ret_expr = None
    elif p == "void_end_extra_stmt":
        ret_ty = "void"
        ret_expr = None
    elif p == "member_arrow":
        ret_expr = "obj->field"
    elif p == "array_idx":
        ret_expr = "arr[0x10]"
    elif p == "cast_ptr":
        ret_ty = "unsigned int *"
        ret_expr = "(unsigned int *) p"
    elif p == "addr_global":
        ret_ty = "int *"
        ret_expr = "&gVal"
    elif p == "neg_num":
        ret_expr = "-1"
    elif p == "hex_ul":
        ret_expr = "0x10uL"

    ret_stmt = "return;" if ret_expr == "" else f"return {ret_expr};"
    if p == "mismatch_ret":
        in_ret = "return 99;"
    else:
        in_ret = ret_stmt

    inner = ""
    if p == "nested_switch":
        inner = "        switch (k) { case 0: break; }\n"
    elif p == "nested_loop":
        inner = f"        while (sub()) {{ if (q) break; {in_ret} }}\n"
    elif p == "bare_inner_loop":
        inner = "        for (j = 0; j < 2; j++) nop();\n"

    decl = f"    int {ret_expr} = 0;\n" if p == "declares_val" and ret_expr == "count" else ""

    if p == "multi_site":
        stmts = (
            f"{decl}{inner}"
            f"        if (a) {{ break; }}\n"
            f"        if (b) {{ {in_ret} }}\n"
            f"        if (c) {{ break; }}\n"
        )
    elif p == "dedup_identical":
        stmts = (
            f"        if (a) {{ break; }}\n"
            f"        if (b) {{ break; }}\n"
        )
    else:
        stmts = f"{decl}{inner}        if (a) {{ break; }}\n        if (b) {{ {in_ret} }}\n"

    if p == "many_loops":
        loops = "\n".join(
            f"    for (i = 0; i < 4; i++) {{\n        if (a{k}) {{ break; }}\n        if (b{k}) {{ {ret_stmt} }}\n    }}\n    {ret_stmt}"
            for k in range(5)
        )
        return f"{ret_ty} {name}(int a0, int b0) {{\n    int i, count = 0;\n{loops}\n}}\n"

    if p == "while_loop":
        loop = f"    while (i < 4) {{\n{stmts}        i++;\n    }}\n"
    elif p == "do_while_loop":
        loop = f"    do {{\n{stmts}        i++;\n    }} while (i < 4);\n"
    else:
        loop = f"    for (i = 0; i < 4; i++) {{\n{stmts}    }}\n"

    tail = ""
    if p == "void_end":
        tail = ""
    elif p == "void_end_extra_stmt":
        tail = "    cleanup();\n"
    else:
        tail = f"    {ret_stmt}\n"

    return f"{ret_ty} {name}(int a, int b, int c, S *obj, int *arr, void *p) {{\n    int i = 0, count = 0;\n{loop}{tail}}}\n"


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"break_as_return.variants": args}
