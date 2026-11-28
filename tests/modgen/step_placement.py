"""Generators for step_placement (tests/module_diff.py)."""

NAMES = ["sprite", "func_8000F000", "draw"]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    ty = rng.choice(["s32", "u32", "s16", "u8"])
    step_op = rng.choice(["tex++;", "tex--;", "tex += 2;", "tex -= 0x4;"])
    idx_op = rng.choice(["n++", "n--"])
    idx_rhs = rng.choice([f"arr[{idx_op}]", f"arr[{idx_op}] + n"])
    idx_stmt = rng.choice([f"    d = &{idx_rhs};", f"    return {idx_rhs};", f"    d = f({idx_rhs});"])
    has_loop = "    while (cond) { work(); }\n" if rng.random() < 0.2 else ""
    addr = "    take(&tex);\n" if rng.random() < 0.1 else ""
    later_read = "    use(v);\n" if rng.random() < 0.2 else ""
    arg_expr = rng.choice(["v - 1", "v + 0x4u", "v + 2"])
    qual = "    volatile s32 z;\n" if rng.random() < 0.08 else ""
    src = (
        f"void {fn}({ty} v, s32 cond) {{\n"
        f"    {ty} tex;\n    s32 n;\n    s32 *d;\n{qual}"
        f"    if (cond) {{\n        a = 1;\n    }} else {{\n        a = 2;\n    }}\n"
        f"    /* comment */\n"
        f"    {step_op}\n"
        f"    if (cond) {{\n        b = 3;\n    }}\n"
        f"{idx_stmt}\n"
        f"    take({arg_expr}, 0);\n"
        f"{later_read}{has_loop}{addr}}}\n"
    )
    return [src, name]


FUNCTIONS = {"step_placement.variants": args}
