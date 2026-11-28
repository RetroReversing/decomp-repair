"""Generators for array_row_guard_pointer (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80005000", "row_guard"]
PERTURB = [None] * 10 + [
    "ne_zero", "dec_lit", "guard_at_zero", "postinc", "unbraced_prev", "label_prev",
    "nested_decl", "volatile_row", "volatile_c", "volatile_status", "atomic_i", "typedef_body",
    "goto_star", "shadow_row", "typeof_shadow", "multi_shadow", "type_shadow", "second_row_arr",
    "macro_index", "macro_row", "macro_elem", "already_local", "include", "asm_ctx", "cpp",
    "unbalanced", "bad_flag_str", "good_flag_str", "bad_flag_list", "many", "missing",
    "omitted_opt", "none_header", "none_header_bad_flag", "unicode",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    elem = rng.choice(["u16", "s32", "u8"])
    row = rng.choice(["row", "tbl"])
    idx = rng.choice(["c", "idx", "α_c" if p == "unicode" else "r"])
    col = rng.choice(["i", "col"])
    width = rng.choice(["8", "16", "4"])
    cmp_part = "!= 0" if p == "ne_zero" else ("== 12" if p == "dec_lit" else "== 0xFFFF")
    decl = f"    {elem} (*{row})[{width}];\n"
    if p == "volatile_row":
        decl = f"    volatile {elem} (*{row})[{width}];\n"
    elif p == "nested_decl":
        decl = f"    {{ {elem} (*{row})[{width}]; }}\n"
    if p == "guard_at_zero":
        return (
            f"typedef unsigned short u16;\n"
            f"void {name}(int {idx}, int {col}) {{if ({row}[{idx}][{col}] {cmp_part}) {{ return; }}\n"
            f"    {elem} (*{row})[{width}];\n}}\n"
        )
    if p == "unbalanced":
        return f"void {name}(int {idx}, int {col}) {{\n{decl}    if (1) {{\n}}\n"
    extra = ""
    if p == "shadow_row":
        extra = f"    {{ unsigned char {row}[4][8]; use({row}); }}\n"
    elif p == "typeof_shadow":
        extra = f"    {{ __typeof__(x) *{row}; use({row}); }}\n"
    elif p == "multi_shadow":
        extra = f"    {{ int a, *{row}; use({row}); }}\n"
    elif p == "type_shadow":
        extra = f"    {{ typedef char {elem}; }}\n"
    elif p == "second_row_arr":
        extra = f"    void (*other)(int); u8 (*{row})[4];\n"
    elif p == "typedef_body":
        extra = "    typedef int T;\n"
    elif p == "goto_star":
        extra = "    goto *ptr;\n"
    elif p == "already_local":
        extra = "    u16 *__repair_guard_row;\n"
    elif p == "unbraced_prev":
        extra = f"    if ({idx})\n"
    elif p == "label_prev":
        extra = "lbl:\n"

    acc = f"{row}[{idx}++][{col}]" if p == "postinc" else f"{row}[{idx}][{col}]"
    if p == "many":
        guards = "\n".join(f"    if ({row}[{idx}][{col}] {cmp_part}) {{ return; }}" for _ in range(8))
    else:
        guards = f"    if ({acc} {cmp_part}) {{\n        return;\n    }}\n"
    pre = "typedef unsigned short u16;\ntypedef signed int s32;\ntypedef unsigned char u8;\n"
    if p == "cpp":
        pre += "namespace N {}\n"
    elif p == "asm_ctx":
        pre += "void g() { __asm__(\"nop\"); }\n"
    return f"{pre}void {name}(int {idx}, int {col}) {{\n{decl}    {row} = get_row();\n{extra}{guards}    use({row}[(u8){idx}][{col}]);\n}}\n"


def header_and_flags(rng, name, p):
    hdr = rng.choice(["", "extern int g;"])
    fl = rng.choice([None, [], ["-O2"]])
    if p == "volatile_c":
        hdr = "extern volatile int c, idx, r, α_c;"
    elif p == "volatile_status":
        hdr = "extern volatile int status;"
    elif p == "atomic_i":
        hdr = "extern _Atomic int i, col;"
    elif p == "macro_index":
        hdr = "#define c (c++)\n#define idx 1\n#define r 1"
    elif p == "macro_row":
        hdr = "#define row other\n#define tbl other"
    elif p == "macro_elem":
        hdr = "#define u16 unsigned short\n#define s32 int\n#define u8 unsigned char"
    elif p == "include":
        hdr = '#include "unknown.h"'
    elif p == "bad_flag_str":
        fl = rng.choice(["-Drow=other", "-O2 -Wp,foo", "@flags"])
    elif p == "good_flag_str":
        fl = "-O2 -G0"
    elif p == "bad_flag_list":
        fl = [rng.choice(["-Drow=other", "-include", "-imacros", "-Wp,x", "-Xpreprocessor", "@rsp"])]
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
    if rng.random() < 0.2 and p not in ("none_header", "none_header_bad_flag", "bad_flag_str", "good_flag_str", "bad_flag_list"):
        return [src, name, hdr]
    return [src, name, hdr, fl]


FUNCTIONS = {"array_row_guard_pointer.variants": args}
