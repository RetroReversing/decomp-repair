"""Generators for goto_store_copy (tests/module_diff.py)."""
from . import common  # noqa: F401

NAMES = ["step_state", "func_80012000", "run_copy"]
PERTURB = [None] * 10 + [
    "many", "reassigned_temp", "read_temp_elsewhere", "temp_substr_label", "comment_in_stmt",
    "unbraced_prev", "nested_decl", "shadow_param", "shadow_local", "multi_decl", "addr_temp",
    "dup_label", "dup_next_label", "next_is_default", "computed_goto", "goto_after_label",
    "same_temp_ptr_label", "bad_s32_u32", "define_s32", "macro_hit", "macro_next", "nested_fn",
    "volatile_ctx", "atomic_ctx", "include", "ifdef_body", "asm_body", "unbalanced",
    "missing", "omitted_opt", "none_header", "none_header_bad_flag", "bad_flag_list",
    "bad_flag_str", "str_flag_ok",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    temp = "v" if p == "temp_substr_label" else "tmp"
    ptr = "tmp" if p == "same_temp_ptr_label" else "p"
    label = "v_store" if p == "temp_substr_label" else "L_store"
    next_lbl = "default" if p == "next_is_default" else "L_next"

    ext = "typedef int s32;\n"
    if p == "bad_s32_u32":
        ext = "typedef unsigned int s32;\n"
    elif p == "define_s32":
        ext = "#define s32 int\n"
    elif p == "volatile_ctx":
        ext += "extern volatile int g;\n"
    elif p == "atomic_ctx":
        ext += "_Atomic int g;\n"
    elif p == "macro_hit":
        ext += "#define FOO 1\n"
    elif p == "macro_next":
        ext += f"#define {next_lbl} other\n"

    param = f"int {temp}, int c" if p == "shadow_param" else "int c"
    decls = f"    s32 {temp};\n    s32 *{ptr};\n"
    if p == "nested_decl":
        decls = f"    if (c) {{\n        s32 {temp};\n    }}\n    s32 *{ptr};\n"
    elif p == "shadow_local":
        decls += f"    if (c) {{\n        int {temp};\n    }}\n"
    elif p == "multi_decl":
        decls = f"    s32 other, {temp};\n    s32 *{ptr};\n"

    body_extra = ""
    if p == "ifdef_body":
        body_extra = "#ifdef X\n    use();\n#endif\n"
    elif p == "asm_body":
        body_extra = '    asm("nop");\n'
    elif p == "nested_fn":
        body_extra = "    int inner(int a) { return a; }\n"
    elif p == "macro_hit":
        body_extra = "    use(FOO);\n"
    elif p == "reassigned_temp":
        body_extra = f"    {temp} = 0;\n"
    elif p == "read_temp_elsewhere":
        body_extra = f"    use({temp});\n"
    elif p == "addr_temp":
        body_extra = f"    take(&{temp});\n"
    elif p == "computed_goto":
        body_extra = f"    void *t = &&{label};\n"

    stmt = f"        {temp} = *{ptr} + 1;\n        goto {label};\n"
    if p == "comment_in_stmt":
        stmt = f"        {temp} = /* c */ *{ptr} + 1;\n        goto {label};\n"

    if p == "many":
        branches = "".join(
            f"    if (c == {i}) {{\n{stmt}    }}\n" for i in range(8)
        )
    elif p == "unbraced_prev":
        branches = f"    if (c)\n{stmt}"
    else:
        branches = f"    if (c) {{\n{stmt}    }}\n"

    store_lbl = f"{label}:\n    *{ptr} = {temp};\n{next_lbl}:\n    return;\n"
    if p == "dup_label":
        store_lbl += f"{label}:\n    return;\n"
    elif p == "dup_next_label":
        store_lbl += f"{next_lbl}:\n    return;\n"

    if p == "goto_after_label":
        content = f"{store_lbl}{branches}"
    else:
        content = f"{branches}{store_lbl}"

    end_brace = "" if p == "unbalanced" else "}\n"
    return f"{ext}void {name}({param}) {{\n{decls}{body_extra}{content}{end_brace}"


def header_and_flags(rng, name, p):
    hdr = rng.choice(["", "extern int g;"])
    fl = rng.choice([None, [], ["-O1"]])
    if p == "include":
        hdr = '#include "x.h"'
    elif p == "bad_flag_list":
        fl = [rng.choice(["-DFOO=1", "-include", "-imacros", "-Wp,x", "-Xpreprocessor", "@flags"])]
    elif p == "bad_flag_str":
        fl = "@flags"
    elif p == "str_flag_ok":
        fl = "-DFOO=1"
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


FUNCTIONS = {"goto_store_copy.variants": args}
