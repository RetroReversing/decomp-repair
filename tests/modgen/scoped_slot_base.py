"""Generators for scoped_slot_base (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80004000", "slot_run"]
PERTURB = [None] * 10 + [
    "single_site", "two_tables", "shadow_param", "shadow_local", "shadow_struct", "multi_decl",
    "missing_extern", "wrong_extern_type", "comment_extern", "volatile_hdr", "atomic_hdr",
    "asm_body", "setjmp_body", "longjmp_body", "ifdef_body", "already_local", "macro_typeof",
    "macro_table", "include", "cpp", "bad_flag_list", "bad_flag_str", "str_flag_ok",
    "many", "missing", "omitted_opt", "none_header", "none_header_bad_flag", "label_same_line",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    ext = "extern char table[];\nextern char table2[];\n"
    if p == "missing_extern":
        ext = ""
    elif p == "wrong_extern_type":
        ext = "extern s32 table[];\n"
    elif p == "comment_extern":
        ext = "/* extern char table[]; */\n"
    elif p == "volatile_hdr":
        ext = "extern volatile char table[];\n"
    elif p == "atomic_hdr":
        ext = "_Atomic int g;\nextern char table[];\n"
    elif p == "cpp":
        ext += "class C {};\n"
    param = "char *table" if p == "shadow_param" else "int idx"
    extra = ""
    if p == "shadow_local":
        extra = "    const char *table;\n"
    elif p == "shadow_struct":
        extra = "    struct S table[2];\n"
    elif p == "multi_decl":
        extra = "    int x, *table;\n"
    elif p == "asm_body":
        extra = "    __asm__(\"nop\");\n"
    elif p == "setjmp_body":
        extra = "    setjmp(jb);\n"
    elif p == "longjmp_body":
        extra = "    longjmp(jb, 1);\n"
    elif p == "ifdef_body":
        extra = "#if 1\n    use();\n#endif\n"
    elif p == "already_local":
        extra = "    char *__repair_site_base;\n"

    if p == "single_site":
        sites = "    p = (idx * 4) + table;\n"
    elif p == "two_tables":
        sites = (
            "    p = (idx * 4) + table;\n"
            "    q = (idx * 4) + table2;\n"
            "    p = (idx * 4) + table;\n"
            "    q = (idx * 4) + table2;\n"
        )
    elif p == "many":
        sites = "".join("    p = (idx * 4) + table;\n" for _ in range(10))
    elif p == "label_same_line":
        sites = "    lbl: p = (idx * 4) + table;\n    p = (idx * 4) + table;\n"
    else:
        sites = (
            "    if (idx) {\n"
            "        p = (idx * 4) + table;\n"
            "    } else {\n"
            "    label:\n"
            "        p = (idx * 4) + table;\n"
            "    }\n"
        )
    return f"{ext}void {name}({param}) {{\n    char *p;\n    char *q;\n{extra}{sites}    use(p);\n}}\n"


def header_and_flags(rng, name, p):
    hdr = rng.choice(["", "extern int g;"])
    fl = rng.choice([None, [], ["-O1"]])
    if p == "include":
        hdr = '#include "x.h"'
    elif p == "macro_typeof":
        hdr = "#define __typeof__(x) int"
    elif p == "macro_table":
        hdr = "#define table other"
    elif p == "bad_flag_list":
        fl = [rng.choice(["-DFOO", "-include", "-imacros", "-Wp,x", "-Xpreprocessor", "@flags"])]
    elif p == "bad_flag_str":
        fl = "@flags"
    elif p == "str_flag_ok":
        fl = "-Dtable=other -O1"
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


FUNCTIONS = {"scoped_slot_base.variants": args}
