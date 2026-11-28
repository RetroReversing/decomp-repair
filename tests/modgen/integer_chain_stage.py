"""Generators for integer_chain_stage (tests/module_diff.py)."""

NAMES = ["blend", "func_80012000", "calc"]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    helper_ty = rng.choice(["s32", "u32", "int"])
    helper_ret = rng.choice(["a + b", "a + 1u", "a++"])
    helper = f"static inline {helper_ty} cell(s32 a, s32 b) {{ return {helper_ret}; }}\n"
    ty = rng.choice(["s32", "int", "signed int", "unsigned int", "u32"])
    cast = "(s32)" if rng.random() < 0.5 else ""
    exprs = [
        f"    v = {cast}((((b - a) * t) >> 12) + a);",
        f"    v = ((v + 1) ^ c) | d;",
        f"    v = (p->x + cell(a, b)) * -2;",
        f"    v = (a + b) & 0xff;",
    ]
    if rng.random() < 0.25:
        exprs.append("    v = v + 1;")
    if rng.random() < 0.2:
        exprs.append("    v = (a + v) * t;")
    if rng.random() < 0.15:
        exprs.append("    v = (a + 1u) * t;")
    if rng.random() < 0.15:
        exprs.append("    v = (a + ext_call()) * t;")
    qual = "    volatile s32 q;\n" if rng.random() < 0.08 else ""
    src = f"{helper}void {fn}(s32 a, s32 b, s32 t, s32 c, s32 d, S *p) {{\n    {ty} v;\n{qual}" + "\n".join(exprs) + "\n}\n"
    return [src, name]


FUNCTIONS = {"integer_chain_stage.variants": args}
