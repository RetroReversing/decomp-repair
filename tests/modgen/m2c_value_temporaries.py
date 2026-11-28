"""Generators for m2c_value_temporaries (tests/module_diff.py)."""
from . import common  # noqa: F401

NAMES = ["update_labels", "func_80018000", "step_entry"]
PERTURB = [None] * 10 + [
    "readback_plain", "readback_cast", "readback_overwritten", "single_temp_only",
    "many_temps_40", "ptr_temp", "narrow_u8_match", "narrow_u16_mismatch",
    "skip_return_goto_volatile", "deref_addr_index", "paren_written", "unparen_written",
    "store_star_ptr", "store_paren_star_ptr", "store_arrow_paren_star",
    "store_subscript_2d", "store_alias_conflict", "store_inc", "store_compound",
    "call_in_value", "sizeof_and_m2c_field_ok", "self_ref_value", "addr_taken_temp",
    "inc_temp", "volatile_in_value", "cross_block_read", "missing", "unclosed",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    if p == "unclosed":
        return f"void {name}(S *p) {{\n    s32 a;\n    a = p->x;\n    use(a);\n"

    if p == "single_temp_only":
        return (
            f"void {name}(S *p) {{\n"
            f"    s32 temp_a0;\n"
            f"    temp_a0 = p->slot * 4;\n"
            f"    use(temp_a0);\n"
            f"}}\n"
        )

    if p == "many_temps_40":
        decls = "".join(f"    s32 t{i};\n" for i in range(42))
        assigns = "".join(f"    t{i} = p->f{i} + {i};\n    use(t{i});\n" for i in range(42))
        return f"void {name}(S *p) {{\n{decls}{assigns}}}\n"

    if p in ("readback_plain", "readback_cast", "readback_overwritten"):
        cast = "(s32) " if p == "readback_cast" else ""
        overwrite = "    p->total = 0;\n" if p == "readback_overwritten" else ""
        return (
            f"void {name}(S *p, int *counts) {{\n"
            f"    s32 temp_a0;\n"
            f"    s32 temp_v1;\n"
            f"    temp_a0 = p->slot * 4;\n"
            f"    temp_v1 = counts[temp_a0];\n"
            f"    p->total = {cast}temp_v1;\n"
            f"{overwrite}"
            f"    use(temp_v1);\n"
            f"}}\n"
        )

    if p == "narrow_u8_match":
        return (
            f"struct S {{ u8 mode; }};\n"
            f"void {name}(struct S *p) {{\n"
            f"    u8 a;\n    u8 b;\n"
            f"    a = p->mode;\n    b = p->mode;\n"
            f"    use(a, b);\n"
            f"}}\n"
        )
    if p == "narrow_u16_mismatch":
        return (
            f"struct S {{ s32 mode; }};\n"
            f"void {name}(struct S *p) {{\n"
            f"    u16 a;\n    u16 b;\n"
            f"    a = p->mode;\n    b = p->mode;\n"
            f"    use(a, b);\n"
            f"}}\n"
        )
    if p == "deref_addr_index":
        return (
            f"void {name}(int *arr, int i) {{\n"
            f"    s32 *ptr;\n    s32 val;\n"
            f"    ptr = &arr[i];\n"
            f"    val = *ptr;\n"
            f"    use(val);\n"
            f"}}\n"
        )

    decls = "    s32 temp_a0;\n    s32 temp_v1;\n"
    if p == "ptr_temp":
        decls = "    s32 *temp_a0;\n    s32 temp_v1;\n"
    elif p == "skip_return_goto_volatile":
        decls = "    volatile s32 v0;\n    s32 temp_a0;\n    s32 temp_v1;\n"

    val0 = "p->slot * 4"
    val1 = "counts[temp_a0]"
    if p == "paren_written":
        val0 = "(p->slot + 1)"
    elif p == "unparen_written":
        val0 = "w"
    elif p == "call_in_value":
        val0 = "foo(p->slot)"
    elif p == "sizeof_and_m2c_field_ok":
        val0 = "sizeof(int) + M2C_FIELD(p, s32 *, 4)"
    elif p == "self_ref_value":
        val0 = "temp_a0 + 1"
    elif p == "volatile_in_value":
        val0 = "volatile_x + 1"

    between = ""
    if p == "store_star_ptr":
        between = "    *out = 0;\n"
    elif p == "store_paren_star_ptr":
        between = "    (*out) = 0;\n"
    elif p == "store_arrow_paren_star":
        between = "    (*out)->other = 0;\n"
    elif p == "store_subscript_2d":
        between = "    grid[i][j] = 0;\n"
    elif p == "store_alias_conflict":
        between = "    counts[0] = 0;\n"
    elif p == "store_inc":
        between = "    w++;\n"
    elif p == "store_compound":
        between = "    w += 1;\n"

    extra = ""
    if p == "addr_taken_temp":
        extra = "    take(&temp_a0);\n"
    elif p == "inc_temp":
        extra = "    temp_a0++;\n"

    tail = "    use(temp_v1);\n"
    if p == "cross_block_read":
        tail = "    if (flag) {\n        use(temp_v1);\n    }\n"

    return (
        f"void {name}(S *p, int *counts, int w, int flag) {{\n"
        f"{decls}"
        f"    temp_a0 = {val0};\n"
        f"    temp_v1 = {val1};\n"
        f"{between}{extra}{tail}"
        f"}}\n"
    )


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    return [source(rng, name, p), name]


FUNCTIONS = {"m2c_value_temporaries.variants": args}
