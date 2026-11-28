"""Generators for index_zero_in_declaration (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80010000", "scroll_page"]


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20)
    if rng.random() < 0.14:
        decls = "".join(f"    s32 i{k};\n" for k in range(4))
        inits = "    s32 z = 1;\n    s32 *p;\n"
        body = "".join(
            f"    if (c) {{ x = {k}; }}\n    i{k} = 0;\n    while (i{k} < 4) {{ i{k}++; }}\n"
            for k in range(4)
        )
        walk = (
            "    p = (0 * 010) + base;\n    use(*p);\n    p += 4;\n"
            if rng.random() < 0.3
            else "    p = (0 * 4) + base;\n    use(*p);\n    p += 4;\n"
        )
        return f"/* é */\nvoid {name}(int c, int x, s32 *base) {{\n{decls}{inits}{body}{walk}}}\n"

    mode = rng.choice(["late_ok"] * 5 + ["walk_ok"] * 5 + [
        "pp_body", "cpp_colon", "late_addr", "late_unused", "late_depth2",
        "late_no_if", "late_no_loop", "late_not_in_loop", "late_neg",
        "late_no_init", "walk_octal", "walk_huge", "walk_addr", "walk_bad_type",
        "walk_wrong_step", "walk_two_steps", "walk_no_reads", "walk_extra_use",
        "walk_base_mut", "walk_label", "walk_all_counters_taken", "walk_postinc",
        "walk_ptr_ptr",
    ])
    if mode.startswith("late_") or mode in ("pp_body", "cpp_colon"):
        init_decl = "" if mode == "late_no_init" else "    s32 init_v = 1;\n"
        pp = "#if 1\n" if mode == "pp_body" else ""
        pp_end = "#endif\n" if mode == "pp_body" else ""
        colon = "    Foo::bar();\n" if mode == "cpp_colon" else ""
        val = "-1" if mode == "late_neg" else "0"
        if_part = "" if mode == "late_no_if" else "    if (c == 0) { x = 1; }\n"
        if mode == "late_addr":
            use_part = "    use(&i);\n    i = 0;\n    while (i < 4) { i++; }\n"
        elif mode == "late_unused":
            use_part = ""
        elif mode == "late_depth2":
            use_part = "    if (c) { i = 0; }\n    while (i < 4) { i++; }\n"
        elif mode == "late_no_loop":
            use_part = f"    i = {val};\n    use(i);\n"
        elif mode == "late_not_in_loop":
            use_part = f"    i = {val};\n    while (c < 4) {{ c++; }}\n"
        else:
            loop_hdr = "lbl:\n    use(i);\n" if rng.random() < 0.3 else "    while (i < 4) { use(i); i++; }\n"
            use_part = f"    i = {val};\n{loop_hdr}"
        return (
            f"/* é */\n{colon}void {name}(int c, int x) {{\n"
            "    int arr[4] = {0};\n"
            "    s32 i;\n"
            f"{init_decl}{pp}{if_part}{use_part}{pp_end}"
            "    return;\n"
            "}\n"
        )

    pty = rng.choice(["s8", "u8", "char", "s16", "u16", "short", "s32", "u32", "int", "f32", "float"])
    step_map = {"s8": "1", "u8": "1", "char": "1", "s16": "0x2uL", "u16": "2", "short": "2",
                "s32": "4", "u32": "0x4", "int": "4", "f32": "4", "float": "4"}
    if mode == "walk_ptr_ptr":
        pty = "s32 *"
        step = "4"
    elif mode == "walk_bad_type":
        pty = "M2C_UNK"
        step = "4"
    elif mode == "walk_octal":
        step = "010"
    elif mode == "walk_huge":
        step = "9999999999999999999999999999999999999999"
    elif mode == "walk_wrong_step":
        step = "8"
    else:
        step = step_map[pty]

    base_expr = rng.choice(["base", "&g_base"])
    cast = "(u8 *)" if rng.random() < 0.5 else ""
    if rng.random() < 0.5:
        rhs = f"{cast}(0 * {step}) + {cast}{base_expr}"
    else:
        rhs = f"{cast}{base_expr} + (0 * {step})"
    lbl = "lbl: " if mode == "walk_label" else ""
    step_stmt = "    p++;\n" if mode == "walk_postinc" or step == "1" else f"    p += {step.rstrip('uUlL') if step.isdigit() else 4};\n"
    if step == "0x2uL":
        step_stmt = "    p += 2;\n"
    elif step == "0x4":
        step_stmt = "    p += 4;\n"
    extra = ""
    if mode == "walk_addr":
        extra = "    use(&p);\n"
    elif mode == "walk_two_steps":
        extra = "    p++;\n"
    elif mode == "walk_extra_use":
        extra = "    use(p);\n"
    elif mode == "walk_base_mut":
        extra = f"    {base_expr.lstrip('&')}++;\n"
    read = "" if mode == "walk_no_reads" else "    use(*p);\n"
    taken = "".join(f"    int p_index{k or ''};\n" for k in range(20)) if mode == "walk_all_counters_taken" else "    int p_index = 0;\n"
    return (
        "/* é */\n"
        f"void {name}({pty} *base) {{\n"
        f"    {pty} *p;\n"
        f"{taken}"
        f"    {lbl}p = {rhs};\n"
        "    while (1) {\n"
        f"{read}{step_stmt}{extra}"
        "    }\n"
        "}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"index_zero_in_declaration.variants": args}
