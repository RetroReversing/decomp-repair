"""Generators for goto_increment_store_inline (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80006000", "store_arms"]
PERTURB = [None] * 10 + [
    "single_if_arm", "stmt_between", "one_arm", "three_arms", "same_label", "dup_label",
    "volatile_val", "atomic_val", "computed_goto", "nested_decl", "shadow", "typeof_shadow",
    "multi", "addr_val", "logical_and_val", "far_300", "bad_s32_u32", "define_s32",
    "macro_hit", "include", "cpp", "unbalanced", "bad_flag_list", "bad_flag_str",
    "str_flag_ok", "missing", "omitted_opt", "none_header", "none_header_bad_flag",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    s32_def = "typedef signed int s32;\n"
    if p == "bad_s32_u32":
        s32_def = "typedef unsigned int s32;\n"
    elif p == "define_s32":
        s32_def = "#define s32 int\n"
    elif p == "cpp":
        s32_def += "class C {};\n"

    val_decl = "    volatile s32 value;\n" if p == "volatile_val" else "    s32 value;\n"
    if p == "nested_decl":
        val_decl = "    { s32 value; }\n"
    extra = ""
    if p == "shadow":
        extra = "    { int value; use(value); }\n"
    elif p == "typeof_shadow":
        extra = "    { __typeof__(value) p; use(p); }\n"
    elif p == "multi":
        extra = "    { int other, value; use(value); }\n"
    elif p == "addr_val":
        extra = "    take(&value);\n"
    elif p == "logical_and_val":
        extra = "    if (choice && value) { use(); }\n"
    elif p == "atomic_val":
        extra = "    _Atomic int z;\n"
    elif p == "computed_goto":
        extra = "    void *t = &&store;\n"

    arm1 = "        one = *p + 1;\n        value = one;\n        goto store;\n"
    if p == "single_if_arm":
        arm1 = "        one = *p + 1;\n        value = one;\n        if (choice) goto store;\n"
    elif p == "far_300":
        arm1 = "        one = *p + 1;\n        value = one;\n" + ("        /* pad */\n" * 35) + "        goto store;\n"

    arm2 = "        value = *p;\n        value += 1;\n        goto store;\n"
    if p == "one_arm":
        arm2 = "        value = *p;\n        value += 1;\n        goto after;\n"

    arm3 = "    if (choice == 2) { value += 1; goto store; }\n" if p == "three_arms" else ""
    between = "    do_something();\n" if p == "stmt_between" else ""
    next_lbl = "store" if p == "same_label" else "after"
    dup = "store:\n" if p == "dup_label" else ""
    if p == "unbalanced":
        return f"{s32_def}void {name}(int choice) {{\n    if (choice) {{\n}}\n"

    return (
        f"{s32_def}void {name}(int choice) {{\n"
        f"    s32 *p;\n"
        f"{val_decl}"
        f"    s32 one;\n"
        f"{extra}"
        f"    if (choice) {{\n{arm1}    }} else {{\n{arm2}    }}\n"
        f"{arm3}"
        f"{dup}"
        f"store:\n"
        f"    *p = value;\n"
        f"{between}"
        f"{next_lbl}:\n"
        f"    return;\n"
        f"}}\n"
    )


def header_and_flags(rng, name, p):
    hdr = rng.choice(["", "extern int g;"])
    fl = rng.choice([None, [], ["-O1"]])
    if p == "include":
        hdr = '#include "unknown.h"'
    elif p == "macro_hit":
        hdr = "#define value other"
    elif p == "bad_flag_list":
        fl = [rng.choice(["-Dvalue=other", "-include", "-imacros", "-Wp,x", "-Xpreprocessor", "@rsp"])]
    elif p == "bad_flag_str":
        fl = "@rsp"
    elif p == "str_flag_ok":
        fl = "-Dvalue=other"
    elif p == "none_header":
        hdr = None
    elif p == "none_header_bad_flag":
        hdr = None
        fl = ["-DFOO=1"]
    return hdr, fl


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB)
    src = source(rng, name, p)
    if p == "omitted_opt":
        return [src, name]
    hdr, fl = header_and_flags(rng, name, p)
    if rng.random() < 0.2 and p not in ("none_header", "none_header_bad_flag", "bad_flag_list", "bad_flag_str", "str_flag_ok"):
        return [src, name, hdr]
    return [src, name, hdr, fl]


FUNCTIONS = {"goto_increment_store_inline.variants": args}
