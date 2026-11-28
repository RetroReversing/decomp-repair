"""Generators for byte_compare_stage (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80003000", "cmp_bytes"]
OPS = ["<", ">", "<=", ">=", "==", "!="]
PERTURB = [None] * 10 + [
    "unbraced_if_body", "unbraced_prev_if", "label_prev", "start_of_body", "no_newline_in_body",
    "decl_at_gt_start", "volatile_hdr", "line_hdr", "line_body", "bad_u8_signed", "bad_u8_u16",
    "missing_u8", "define_u8", "already_local", "already_local_comment", "cpp_class", "include",
    "ifdef_body", "asm_body", "macro_local", "macro_if", "macro_name", "bad_flag_list",
    "bad_flag_str", "str_flag_ok", "many", "missing", "omitted_opt", "none_header", "none_header_bad_flag", "comment_right",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    u8_def = "typedef unsigned char u8;\n"
    if p == "bad_u8_signed":
        u8_def = "typedef signed char u8;\n"
    elif p == "bad_u8_u16":
        u8_def = "typedef unsigned short u8;\n"
    elif p == "missing_u8":
        u8_def = ""
    elif p == "define_u8":
        u8_def = "#define u8 unsigned char\n"
    elif p == "cpp_class":
        u8_def += "class C {};\n"
    if p == "line_hdr":
        u8_def += "int ln = __LINE__;\n"
    op = rng.choice(OPS)
    right = "(u8) /* r */ *(tb + j)" if p == "comment_right" else "(u8) *(tb + j)"
    cond = f"if ((u8) *(ta + i) {op} {right})"
    body_stmt = "use();" if p == "unbraced_if_body" else "{ use(); }"
    if p == "no_newline_in_body":
        return f"{u8_def}void {name}(int i, int j) {{ {cond} {{ use(); }} }}\n"
    if p == "decl_at_gt_start":
        return f"{u8_def}void {name}(int i, int j) {{ {cond} {{ use();\n}} }}\n"
    prefix = ""
    if p == "unbraced_prev_if":
        prefix = "    if (i)\n"
    elif p == "label_prev":
        prefix = "label:\n"
    elif p == "ifdef_body":
        prefix = "#ifdef X\n    use();\n#endif\n"
    elif p == "asm_body":
        prefix = "    asm(\"nop\");\n"
    elif p == "line_body":
        prefix = "    use(__LINE__);\n"
    elif p == "already_local":
        prefix = "    u8 __repair_compare_byte;\n"
    elif p == "already_local_comment":
        prefix = "    /* __repair_compare_byte */\n"
    if p == "many":
        ifs = "\n".join(f"    if ((u8) *(ta + i) {rng.choice(OPS)} {right}) {{ use(); }}" for _ in range(10))
    elif p == "start_of_body":
        ifs = f"    {cond} {body_stmt}"
        return f"{u8_def}void {name}(int i, int j) {{\n{ifs}\n}}\n"
    else:
        ifs = f"    {cond} {body_stmt}\n"
    return f"{u8_def}extern char ta[];\nextern char tb[];\nvoid {name}(int i, int j) {{\n{prefix}{ifs}}}\n"


def header_and_flags(rng, name, p):
    hdr = rng.choice(["", "extern int g;", "/* typedef signed char u8; */"])
    fl = rng.choice([None, [], ["-O1"]])
    if p == "volatile_hdr":
        hdr = "extern volatile char ta[];"
    elif p == "include":
        hdr = '#include "x.h"'
    elif p == "macro_local":
        hdr = "#define __repair_compare_byte x"
    elif p == "macro_if":
        hdr = "#define if(x) x"
    elif p == "macro_name":
        hdr = f"#define {name} other"
    elif p == "bad_flag_list":
        fl = [rng.choice(["-DFOO", "-include", "-imacros", "-Wp,x", "-Xpreprocessor", "@rsp"])]
    elif p == "bad_flag_str":
        fl = "@rsp"
    elif p == "str_flag_ok":
        fl = "-DFOO -O1"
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


FUNCTIONS = {"byte_compare_stage.variants": args}
