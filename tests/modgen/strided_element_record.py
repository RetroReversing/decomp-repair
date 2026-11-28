"""Generators for strided_element_record (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_8000C000", "draw_list"]


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20)
    if rng.random() < 0.14:
        return (
            "/* é */\n"
            "extern u8 D1;\n"
            "extern s16 D2[];\n"
            f"void {name}(int i) {{\n"
            "    s32 x = M2C_FIELD(((char *)(&D1) + i * 0x10), s32 *, 0x4);\n"
            "    draw(0, ((s8 *)&D1 + i * 0x10));\n"
            "    s16 y = M2C_FIELD(((u8 *)(&D2) + i * 0x8), s16 *, 0x2);\n"
            "}\n"
        )
    sym = rng.choice(["D_80001000", "c", "s8_tbl"])
    decl_ty = rng.choice(["u8", "s8", "s16", "s32", "M2C_UNK", "f64"])
    cast = rng.choice(["char", "s8", "u8"])
    paren_sym = f"(&{sym})" if rng.random() < 0.5 else f"&{sym}"
    stride = rng.choice([
        "0x10", "0x20", "16", "8U", "8L", "0x10U", "٢0", "0٢", "٠0", "٠٢",
        "010", "0x1000000000000000000000000000000000", "9" * 4305,
    ])
    mode = rng.choice(["ok"] * 8 + [
        "missing_decl", "diff_stride", "outside_use_before", "outside_use_in",
        "unclosed_field", "two_args", "other_sym", "bad_kind", "bad_off",
        "octal_off", "suffixed_off", "unicode_off", "misaligned", "oom_stride",
        "conflict", "no_members", "overlap", "leading_pad", "middle_pad", "trailing_pad",
    ])
    decl = "" if mode == "missing_decl" else f"extern {decl_ty} {sym}" + ("[];\n" if rng.random() < 0.4 else ";\n")
    pre_use = f"void helper(void) {{ use({sym}); }}\n" if mode == "outside_use_before" else ""
    sum_expr = f"(({cast} *){paren_sym} + i * {stride})"
    lines = []
    if mode == "unclosed_field":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, 0;")
    elif mode == "two_args":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *);")
        lines.append(f"    y = M2C_FIELD({sum_expr}, s32 *, 0x4);")
    elif mode == "other_sym":
        lines.append("    x = M2C_FIELD(((char *)&OTHER + i * 0x10), s32 *, 0);")
        lines.append(f"    y = M2C_FIELD({sum_expr}, s32 *, 0x4);")
    elif mode == "bad_kind":
        lines.append(f"    x = M2C_FIELD({sum_expr}, f64 *, 0);")
    elif mode == "bad_off":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, bad);")
    elif mode == "octal_off":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, 010);")
    elif mode == "suffixed_off":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, 0x4U);")
    elif mode == "unicode_off":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, ٤);")
    elif mode == "misaligned":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, 1);")
    elif mode == "oom_stride":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, 0x40);")
    elif mode == "conflict":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, 0);")
        lines.append(f"    y = M2C_FIELD({sum_expr}, f32 *, 0);")
    elif mode == "no_members":
        lines.append(f"    draw(0, {sum_expr});")
    elif mode == "overlap":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, 0);")
        lines.append(f"    y = M2C_FIELD({sum_expr}, s16 *, 2);")
    elif mode == "leading_pad":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, 0x4);")
    elif mode == "middle_pad":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s16 *, 0);")
        lines.append(f"    y = M2C_FIELD({sum_expr}, s32 *, 0x8);")
    elif mode == "trailing_pad":
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, 0);")
    else:
        lines.append(f"    x = M2C_FIELD({sum_expr}, s32 *, 0x4);")
        lines.append(f"    y = M2C_FIELD({sum_expr}, s16 *, 0x8);")
        lines.append(f"    draw(0, {sum_expr});")
    if mode == "diff_stride":
        lines.append(f"    z = M2C_FIELD(((char *)&{sym} + i * 0x24), s32 *, 0);")
    if mode == "outside_use_in":
        lines.append(f"    use({sym});")
    return f"/* é */\n{decl}{pre_use}void {name}(int i, int x, int y, int z) {{\n" + "\n".join(lines) + "\n}\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"strided_element_record.variants": args}
