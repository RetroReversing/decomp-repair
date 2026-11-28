"""Generators for stored_stack_run (tests/module_diff.py)."""
from . import common  # noqa: F401

NAMES = ["draw_sprite", "func_80013000", "fill_vec"]
PERTURB = [None] * 10 + [
    "s32_run", "u32_run", "float_int_run", "prefix_only_match", "call_between",
    "brace_between", "token_reassigned_between", "token_compare_ok", "extra_use",
    "unbraced_prev_store", "store_has_call", "store_has_inc", "store_has_assign",
    "mixed_types_same_offset", "dup_kind_offset_order", "dup_kind_offset_limit4",
    "gap_in_offsets", "many_runs", "goto_body", "asm_body",
    "volatile_body", "unclosed_call", "keyword_call_between", "whitespace_arg",
    "huge_offset", "missing", "comment_in_value",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    ty = "f32"
    if p == "s32_run":
        ty = "s32"
    elif p == "u32_run":
        ty = "u32"
    elif p == "float_int_run":
        ty = rng.choice(["float", "int"])

    if p == "huge_offset":
        return (
            f"void {name}(float x, float y) {{\n"
            f"    f32 spFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF;\n"
            f"    spFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF = x;\n"
            f"    f(spFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF);\n"
            f"}}\n"
        )

    if p == "many_runs":
        decls, stores, calls = [], [], []
        for r in range(6):
            base = 0x10 + r * 0x10
            n0, n1 = f"sp{base:x}", f"sp{base + 4:x}"
            decls.append(f"    s32 {n0};\n    s32 {n1};\n")
            stores.append(f"    {n0} = a{r};\n    {n1} = b{r};\n    sink(a{r}, b{r});\n")
        return f"void {name}(int a0, int b0, int a1, int b1, int a2, int b2, int a3, int b3, int a4, int b4, int a5, int b5) {{\n{''.join(decls)}{''.join(stores)}}}\n"

    decls = f"    {ty} sp40;\n    {ty} sp44;\n    {ty} sp48;\n"
    if p == "mixed_types_same_offset":
        decls = "    f32 sp0a;\n    s32 sp0A;\n    f32 sp0e;\n"
        return (
            f"void {name}(float x, float y) {{\n"
            f"{decls}"
            f"    sp0a = x;\n    sp0e = y;\n"
            f"    guPos(x, y);\n"
            f"}}\n"
        )
    elif p == "dup_kind_offset_order":
        t1, t2 = rng.choice([("s32", "f32"), ("f32", "s32")])
        return (
            f"void {name}({t1} x, {t1} y, {t2} fx, {t2} fy) {{\n"
            f"    {t1} sp0a;\n    {t2} sp0A;\n    {t1} sp000a;\n    {t1} sp0e;\n    {t2} sp0E;\n"
            f"    sp0a = 1;\n"
            f"    sp000a = x;\n"
            f"    sp0e = y;\n"
            f"    sp0A = fx;\n"
            f"    sp0E = fy;\n"
            f"    guPos(x, y, fx, fy);\n"
            f"}}\n"
        )
    elif p == "dup_kind_offset_limit4":
        t1, t2 = rng.choice([("s32", "f32"), ("f32", "s32")])
        return (
            f"void {name}({t1} x, {t1} y, {t2} fx, {t2} fy) {{\n"
            f"    s32 sp10;\n    s32 sp14;\n"
            f"    s32 sp20;\n    s32 sp24;\n"
            f"    s32 sp30;\n    s32 sp34;\n"
            f"    {t1} sp5a;\n    {t2} sp5A;\n    {t1} sp05a;\n    {t1} sp5e;\n    {t2} sp5E;\n"
            f"    sp10 = 10;\n    sp14 = 11;\n"
            f"    sp20 = 20;\n    sp24 = 21;\n"
            f"    sp30 = 30;\n    sp34 = 31;\n"
            f"    sp5a = 1;\n"
            f"    sp05a = x;\n    sp5e = y;\n"
            f"    sp5A = fx;\n    sp5E = fy;\n"
            f"    guPos(10, 11, 20, 21, 30, 31, x, y, fx, fy);\n"
            f"}}\n"
        )
    elif p == "gap_in_offsets":
        decls = f"    {ty} sp40;\n    {ty} sp48;\n"
        return f"void {name}(int x, int y) {{\n{decls}    sp40 = x;\n    sp48 = y;\n    guPos(x, y);\n}}\n"

    v0 = "tx /* c */" if p == "comment_in_value" else "tx"
    v1 = "ty"
    v2 = "-15000.0f"
    if p == "store_has_call":
        v0 = "get_x()"
    elif p == "store_has_inc":
        v0 = "tx++"
    elif p == "store_has_assign":
        v0 = "(tx = 1)"

    body_pre = ""
    if p == "goto_body":
        body_pre = "    goto done;\ndone:\n"
    elif p == "asm_body":
        body_pre = '    asm("nop");\n'
    elif p == "volatile_body":
        body_pre = "    volatile int v;\n"

    if p == "unbraced_prev_store":
        s_lines = f"    if (flag)\n        sp40 = {v0};\n    sp44 = {v1};\n    sp48 = {v2};\n"
    else:
        s_lines = f"    sp40 = {v0};\n    sp48 = {v2};\n    sp44 = {v1};\n"

    between = ""
    if p == "call_between":
        between = "    helper();\n"
    elif p == "brace_between":
        between = "    { int k = 1; }\n"
    elif p == "token_reassigned_between":
        between = "    tx = 0;\n"
    elif p == "token_compare_ok":
        between = "    if (tx == 0) ;\n"
    elif p == "keyword_call_between":
        between = "    if (flag) ;\n"

    extra = "    use(sp44);\n" if p == "extra_use" else ""

    if p == "prefix_only_match":
        call_args = f"m, a, {v0}, {v1}, 99.0f"
    elif p == "whitespace_arg":
        call_args = f"m, a,   {v0} , {v1} , {v2}  "
    else:
        call_args = f"m, a, {v0}, {v1}, {v2}"

    call_end = ";" if p == "unclosed_call" else ");"
    return (
        f"void {name}(int m, int a, {ty} tx, {ty} ty, int flag) {{\n"
        f"{body_pre}{decls}{s_lines}{between}{extra}"
        f"    guPos({call_args}{call_end}\n"
        f"}}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"stored_stack_run.variants": args}
