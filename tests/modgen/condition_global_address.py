"""Generators for condition_global_address (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80008000", "check_flags"]
PERTURB = [None] * 10 + [
    "unsigned_char", "unbraced_if", "unbraced_prev", "label_prev", "shadow_param", "multi_decl",
    "for_multi_decl", "addr_cond", "write_cond", "postinc_cond", "preinc_cond", "shl_assign_cond",
    "logical_and_cond", "one_use", "volatile_sym", "volatile_body", "atomic_body", "line_body",
    "line_ctx", "comment_colons", "nested_fn", "already_local", "macro_cont", "macro_sym",
    "include", "ifdef_body", "cpp", "no_nl_in_body", "cond_braces", "bad_flag_list",
    "bad_flag_str", "str_flag_ok", "many", "missing", "omitted_opt", "none_header", "none_header_bad_flag",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    sym = rng.choice(["flag", "gState"])
    ty = "unsigned char" if p == "unsigned_char" else "u8"
    ext = f"typedef unsigned char u8;\nextern {ty} {sym};\n"
    if p == "volatile_sym":
        ext = f"typedef unsigned char u8;\nextern volatile {ty} {sym};\n"
    elif p == "comment_colons":
        ext += "// c::d\n"
    elif p == "line_ctx":
        ext += "int ln = __LINE__;\n"
    elif p == "cpp":
        ext += "class C {};\n"

    param = f"int {sym}" if p == "shadow_param" else "int x"
    if p == "no_nl_in_body":
        return f"{ext}void {name}({param}) {{ if (({sym} == 1) || (store(), {sym} == 1)) {{ use(); }} }}\n"

    cond = f"({sym} == 1) || (store(), {sym} == 1)"
    if p == "addr_cond":
        cond = f"({sym} == 1) || (&{sym} != 0)"
    elif p == "write_cond":
        cond = f"({sym} == 1) || ({sym} = 1)"
    elif p == "postinc_cond":
        cond = f"({sym} == 1) || ({sym}++ == 1)"
    elif p == "preinc_cond":
        cond = f"({sym} == 1) || (++{sym} == 1)"
    elif p == "shl_assign_cond":
        cond = f"({sym} == 1) || ({sym} <<= 1)"
    elif p == "logical_and_cond":
        cond = f"(x && {sym}) || ({sym} == 2)"
    elif p == "one_use":
        cond = f"({sym} == 1)"
    elif p == "cond_braces":
        cond = f"({sym} == 1) || ({{ {sym} == 2; }})"

    prefix = ""
    if p == "unbraced_prev":
        prefix = "    if (x)\n"
    elif p == "label_prev":
        prefix = "label:\n"
    elif p == "multi_decl":
        prefix = f"    int y, {sym};\n"
    elif p == "for_multi_decl":
        prefix = f"    for (int y, {sym}; y; y--) {{ }}\n"
    elif p == "volatile_body":
        prefix = "    volatile int z;\n"
    elif p == "atomic_body":
        prefix = "    _Atomic int z;\n"
    elif p == "line_body":
        prefix = "    use(__LINE__);\n"
    elif p == "nested_fn":
        prefix = "    int inner(int a) { return a; }\n"
    elif p == "already_local":
        prefix = "    u8 *__repair_byte_address;\n"
    elif p == "ifdef_body":
        prefix = "#ifdef X\n    use();\n#endif\n"

    if_body = "use();" if p == "unbraced_if" else "{ use(); }"
    if p == "many":
        ifs = "\n".join(f"    if (({sym} == 1) || (store(), {sym} == 1)) {{ use(); }}" for _ in range(10))
    else:
        ifs = f"    if ({cond}) {if_body}\n"
    return f"{ext}void {name}({param}) {{\n{prefix}{ifs}}}\n"


def header_and_flags(rng, name, p):
    hdr = rng.choice(["", "extern int g;"])
    fl = rng.choice([None, [], ["-O1"]])
    if p == "include":
        hdr = '#include "x.h"'
    elif p == "macro_sym":
        hdr = "#define flag other\n#define gState other"
    elif p == "macro_cont":
        hdr = "#define OTHER \\\n    flag"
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


FUNCTIONS = {"condition_global_address.variants": args}
