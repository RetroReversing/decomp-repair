"""Generators for compare_before_step (tests/module_diff.py)."""
from . import common  # noqa: F401

NAMES = ["fade_out", "func_80016000", "tick_timer"]
PERTURB = [None] * 10 + [
    "u8_narrow", "s8_narrow", "u16_narrow", "s16_narrow", "char_narrow",
    "unsigned_char_narrow", "signed_short_narrow", "word_s32", "word_u32",
    "word_int", "word_unsigned_int", "word_signed_int", "step_plus_1",
    "step_sub_4", "step_add_hex_u", "neg_rhs_cmp", "or_lhs_cmp", "and_mid_cmp",
    "return_ctx", "many_locals", "few_hits", "addr_taken", "inconsistent_step",
    "loop_between", "neg_depth_between", "cmp_outside_if", "else_stmt_start",
    "inner_block_assign", "flag_exists", "rest_empty", "octal_k", "octal_k_08",
    "huge_hex_k", "cpp_file", "missing", "unicode_ident",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    if p == "cpp_file":
        return f"class C {{}};\nvoid {name}(void) {{ }}\n"
    if p == "unicode_ident":
        return (
            f"void {name}(S *p) {{\n"
            f"    s32 café;\n"
            f"    café = p->timer;\n"
            f"    p->a = café - 1;\n"
            f"    if (café - 1 < 5) {{ done(); }}\n"
            f"}}\n"
        )

    ty = "s8"
    if p == "u8_narrow":
        ty = "u8"
    elif p == "u16_narrow":
        ty = "u16"
    elif p == "s16_narrow":
        ty = "s16"
    elif p == "char_narrow":
        ty = "char"
    elif p == "unsigned_char_narrow":
        ty = "unsigned char"
    elif p == "signed_short_narrow":
        ty = "signed short"
    elif p == "word_s32":
        ty = "s32"
    elif p == "word_u32":
        ty = "u32"
    elif p == "word_int":
        ty = "int"
    elif p == "word_unsigned_int":
        ty = "unsigned int"
    elif p == "word_signed_int":
        ty = "signed int"

    op = "+" if p in ("step_plus_1", "step_add_hex_u") else "-"
    k = "1"
    if p == "step_sub_4":
        k = "4"
    elif p == "step_add_hex_u":
        k = "0x10u"
    elif p == "octal_k":
        k = "010"
    elif p == "octal_k_08":
        k = "08"
    elif p == "huge_hex_k":
        k = "0x1000000000000000000000000000000000001"

    if p == "many_locals":
        blocks = []
        for idx in range(3):
            v = f"n{idx}"
            blocks.append(
                f"    s32 {v};\n"
                f"    {v} = p->t{idx};\n"
                f"    p->a{idx} = {v} - 1;\n"
                f"    if ({v} - 1 < 5) {{ hit({idx}); }}\n"
            )
        return f"void {name}(S *p) {{\n{''.join(blocks)}}}\n"

    n = "n"
    extra_decl = "    int n_before;\n" if p == "flag_exists" else ""
    addr = f"    take(&{n});\n" if p == "addr_taken" else ""
    assign = f"    if (flag) {{\n        {n} = p->timer;\n    }}\n" if p == "inner_block_assign" else f"    {n} = p->timer;\n"
    between = ""
    if p == "loop_between":
        between = "    while (tick()) { }\n"
    elif p == "neg_depth_between":
        return f"void {name}(S *p) {{\n    s32 {n};\n    if (flag) {{\n        {n} = p->timer;\n    }}\n    p->a = {n} - 1;\n    if ({n} - 1 < 5) {{ done(); }}\n}}\n"

    use1 = f"    p->a = {n} {op} {k};\n"
    if p == "inconsistent_step":
        use1 = f"    p->a = {n} + 2;\n"
    elif p == "else_stmt_start":
        use1 = f"    if (flag) {{ x(); }} else p->a = {n} {op} {k};\n"
    elif p == "rest_empty":
        use1 = ""
    elif p == "few_hits":
        return f"void {name}(S *p) {{\n    {ty} {n};\n    {n} = p->timer;\n    p->a = {n} - 1;\n}}\n"

    use2 = f"    p->b = ({n} {op} {k});\n" if p != "rest_empty" else ""
    ret = f"    return {n} {op} {k};\n" if p == "return_ctx" else ""

    rhs = "-5" if p == "neg_rhs_cmp" else "LIMIT"
    if rhs == "LIMIT":
        rhs = "10"
    cmp_expr = f"({n} {op} {k}) < {rhs}"
    if p == "or_lhs_cmp":
        if_stmt = f"    if ({n} {op} {k} <= {rhs} || flag) {{\n        done();\n    }}\n"
    elif p == "and_mid_cmp":
        if_stmt = f"    if (flag && {cmp_expr} && ready) {{\n        done();\n    }}\n"
    elif p == "cmp_outside_if":
        if_stmt = f"    done = ({cmp_expr});\n"
    else:
        if_stmt = f"    if ({cmp_expr} || flag) {{\n        done();\n    }}\n"

    return (
        f"void {name}(S *p, int flag, int ready) {{\n"
        f"    {ty} {n};\n{extra_decl}{addr}{assign}{between}{use1}{use2}{if_stmt}{ret}"
        f"}}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"compare_before_step.variants": args}
