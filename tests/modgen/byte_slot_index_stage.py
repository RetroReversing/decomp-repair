"""Generators for byte_slot_index_stage (tests/module_diff.py)."""
from . import common  # noqa: F401

NAMES = ["stage_slot", "func_80010000", "slot_step"]
PERTURB = [None] * 10 + [
    "hex_64", "upper_hex_mask", "two_sites_same_dest_table", "two_sites_diff_dest_same_table",
    "two_sites_diff_table", "many", "same_table_slots", "unbraced_prev", "label_prev",
    "default_label_prev", "case_label_prev", "inline_label_after_stmt", "header_externs",
    "missing_table_decl", "wrong_slots_type", "shadow_param", "shadow_local", "multi_decl_shadow",
    "macro_hit", "macro_typeof", "macro_name", "already_local", "volatile_ctx", "atomic_ctx",
    "line_ctx", "include", "cpp", "asm_body", "ifdef_body", "no_nl_after_brace",
    "comment_in_read", "missing", "omitted_opt", "none_header", "none_header_bad_flag",
    "bad_flag_list", "bad_flag_str", "str_flag_ok",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    table = "gTable"
    slots = "gTable" if p == "same_table_slots" else "gSlots"
    dest = rng.choice(["out", "ptr"])
    arg = rng.choice(["idx", "arg0"])

    ext = f"extern unsigned char {table}[];\nextern char {slots}[];\n"
    if p == "header_externs":
        ext = ""
    elif p == "missing_table_decl":
        ext = f"extern char {slots}[];\n"
    elif p == "wrong_slots_type":
        ext = f"extern unsigned char {table}[];\nextern unsigned char {slots}[];\n"
    elif p == "volatile_ctx":
        ext += "extern volatile int v;\n"
    elif p == "atomic_ctx":
        ext += "_Atomic int a;\n"
    elif p == "line_ctx":
        ext += "int ln = __LINE__;\n"
    elif p == "cpp":
        ext += "namespace N {}\n"
    elif p == "macro_hit":
        ext += "#define idx 1\n"
    elif p == "macro_typeof":
        ext += "#define __typeof__(x) int\n"
    elif p == "macro_name":
        ext += f"#define {name} other\n"

    param = f"int {table}, int {arg}" if p == "shadow_param" else f"int {arg}"
    if p == "no_nl_after_brace":
        return f"{ext}void {name}({param}) {{ {dest} = ((*( {table} + (({arg} & 0xffff) * 100))) * 4) + {slots}; }}\n"

    mask = "0XFFFF" if p == "upper_hex_mask" else "0xffff"
    scale = "0x64" if p == "hex_64" else "100"
    read = f"*({table} + (({arg} & {mask}) * {scale}))"
    if p == "comment_in_read":
        read = f"*( /* c */ {table} + (({arg} & {mask}) * {scale}))"
    stmt = f"    {dest} = ({read} * 4) + {slots};\n"

    prefix = f"    int {dest};\n"
    if p == "shadow_local":
        prefix += f"    char *{slots};\n"
    elif p == "multi_decl_shadow":
        prefix += f"    int other, {table};\n"
    elif p == "already_local":
        prefix += "    int __repair_slot_index;\n"
    elif p == "asm_body":
        prefix += '    asm("nop");\n'
    elif p == "ifdef_body":
        prefix += "#ifdef X\n    use();\n#endif\n"

    if p == "unbraced_prev":
        body = f"    if ({arg})\n{stmt}"
    elif p == "label_prev":
        body = f"entry_lbl:\n{stmt}"
    elif p == "default_label_prev":
        body = f"    switch ({arg}) {{\n    default:\n{stmt}    }}\n"
    elif p == "case_label_prev":
        body = f"    switch ({arg}) {{\n    case 1:\n{stmt}    }}\n"
    elif p == "inline_label_after_stmt":
        body = f"    x = 1; entry_lbl:\n{stmt}"
    elif p == "two_sites_same_dest_table":
        body = stmt + stmt
    elif p == "two_sites_diff_dest_same_table":
        body = stmt + f"    other_dest = ({read} * 4) + {slots};\n"
    elif p == "two_sites_diff_table":
        ext = f"extern unsigned char {table}[];\nextern unsigned char gTable2[];\nextern char {slots}[];\n"
        body = stmt + f"    other_dest = ((*(gTable2 + (({arg} & {mask}) * {scale}))) * 4) + {slots};\n"
    elif p == "many":
        body = "".join(
            f"    dest{i} = ((*( {table} + (({arg} & {mask}) * {scale}))) * 4) + {slots};\n"
            for i in range(8)
        )
    else:
        body = stmt

    return f"{ext}void {name}({param}) {{\n{prefix}{body}}}\n"


def header_and_flags(rng, name, p):
    hdr = rng.choice(["", "extern int g;"])
    fl = rng.choice([None, [], ["-O1"]])
    if p == "header_externs":
        hdr = "extern unsigned char gTable[];\nextern char gSlots[];\n"
    elif p == "include":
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


FUNCTIONS = {"byte_slot_index_stage.variants": args}
