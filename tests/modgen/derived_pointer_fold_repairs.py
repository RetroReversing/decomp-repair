"""Generators for derived_pointer_fold_repairs (tests/module_diff.py): the test's two-pointer loop, mutated."""
from . import common


def variants(rng):
    ty = rng.choice(["u16", "u16", "u8", "s32", "f32", "void", "u64", "short"])
    ty2 = ty if rng.random() < .93 else "u16"
    bump = rng.choice(["0x1E"] * 6 + ["30", "1", "0x0", "0x10", "7", "010"])
    step = rng.choice(["0x22", "34", "2"])
    off = rng.choice(["-0x18"] * 5 + ["0", "4", "-4", "0x0", "0x1", "-0x8", "-010"])
    use1 = rng.choice([f"M2C_FIELD(field, u16 *, {off})", f"M2C_FIELD( field , s32 *, {off} )", "field[3]", f"M2C_FIELD(field, s32 *, 0)"])
    use2 = f"M2C_FIELD(rec, u16 *, 0)" if rng.random() < .7 else "*rec"
    upd = rng.choice([f"rec += {step};\n        field = rec + {bump};"] * 8 + [f"rec += {step};\n        field += 3;", f"rec += {step};", f"field = rec + {bump};\n        rec += {step};", f"rec++;\n        field = rec + {bump};", f"rec += {step};\n        field = rec + 0x1F;"])
    decl_f = rng.choice([f"    {ty2} *field;\n"] * 9 + ["", "    u16 field;\n", f"    unsigned {ty2} *field;\n"])
    decl_r = f"    {ty} *rec;\n" if rng.random() < .93 else f"    {ty}* rec;\n"
    init = rng.choice([f"    rec = start;\n    field = rec + {bump};\n"] * 8 + [f"    rec = start;\n    field = other + {bump};\n", f"    rec = start;\n    field = rec + {bump};\n    field = rec + 8;\n", f"    rec = start;\n    field = rec - {bump};\n"])
    tail = rng.choice(["        count -= 1;\n"] * 7 + ["        g(&field);\n", "        g(&rec);\n", "        field++;\n", "        ++field;\n", "        field = 0;\n"])
    src = (f"void f({ty} *start, s32 count)\n{{\n{decl_r}{decl_f}{init}    do {{\n        use({use1}, {use2});\n        {upd}\n{tail}    }} while (count > 0);\n}}\n")
    if rng.random() < .05:
        src = src.replace("count > 0);\n}", "count > 0);")
    if rng.random() < .05:
        src = src.replace("    do {", "    #define Q 1\n    do {")
    if rng.random() < .05:
        src += "\n" + common.c_text(rng, 4)
    return [src, rng.choice(["f"] * 9 + ["h"])]


FUNCTIONS = {"derived_pointer_fold_repairs.variants": variants}
