"""Generators for byte_compare_local_swap (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80001000", "state_step"]
OPS = ["<", ">", "<=", ">="]
PERTURB = [None] * 10 + [
    "eq", "postinc", "call", "volatile_local", "volatile_hdr", "int_local", "no_decl",
    "cpp_class", "cpp_ns", "cpp_colons", "include", "include_next", "import", "ifdef_body",
    "asm_body", "atomic_body", "macro_hit", "macro_if", "macro_u8", "macro_name", "macro_cont",
    "bad_flag_list", "bad_flag_str", "str_flag_ok", "comment_read", "many", "missing",
    "omitted_opt", "none_header", "none_header_bad_flag", "unicode",
]


def source(rng, name, p):
    if p == "missing":
        name = "other"
    tbl = rng.choice(["table", "buf", "src_arr"])
    idx = rng.choice(["i", "idx", "α_i" if p == "unicode" else "k"])
    local = rng.choice(["value", "b", "cur_u8"])
    op = "==" if p == "eq" else rng.choice(OPS)
    read = f"(u8) /* c */ *({tbl} + {idx})" if p == "comment_read" else f"(u8) *({tbl} + {idx})"
    if p == "postinc":
        read = f"(u8) *({tbl} + {idx}++)"
    elif p == "call":
        read = f"(u8) *({tbl} + get())"
    decl = f"    u8 {local};\n"
    if p == "volatile_local":
        decl = f"    volatile u8 {local};\n"
    elif p == "int_local":
        decl = f"    int {local};\n"
    elif p == "no_decl":
        decl = ""
    extra = ""
    if p == "ifdef_body":
        extra = "#ifdef FOO\n    use();\n#endif\n"
    elif p == "asm_body":
        extra = "    __asm__(\"nop\");\n"
    elif p == "atomic_body":
        extra = "    _Atomic int z;\n"
    elif p == "macro_cont":
        extra = ""
    pre = "typedef unsigned char u8;\nextern char table[];\n"
    if p == "cpp_class":
        pre += "class C {};\n"
    elif p == "cpp_colons":
        pre += "// a::b\n"
    elif p == "macro_cont":
        pre += f"#define IGNORED \\\n    {idx}\n"
    if p == "many":
        ifs = "\n".join(f"    if ((u8) *({tbl} + {idx}) {rng.choice(OPS)} {local}) {{ use(); }}" for _ in range(10))
    else:
        ifs = f"    if ({read} {op} {local}) {{ use(); }}\n"
    return f"{pre}void {name}(int {idx}) {{\n{decl}{extra}{ifs}}}\n"


def header_and_flags(rng, name, p):
    hdr = rng.choice(["", "extern int g;", "/* volatile int x; */"])
    fl = rng.choice([None, [], ["-O1", "-mgp32"]])
    if p == "volatile_hdr":
        hdr = "extern volatile int g;"
    elif p == "cpp_ns":
        hdr = "namespace N {}"
    elif p == "include":
        hdr = '#include "x.h"'
    elif p == "include_next":
        hdr = "#include_next <x.h>"
    elif p == "import":
        hdr = '#import "x.h"'
    elif p == "macro_hit":
        hdr = "#define table other"
    elif p == "macro_if":
        hdr = "#define if(x) x"
    elif p == "macro_u8":
        hdr = "#define u8 unsigned char"
    elif p == "macro_name":
        hdr = f"#define {name} other"
    elif p == "bad_flag_list":
        fl = [rng.choice(["-DFOO=1", "-include", "-imacros", "-Wp,foo", "-Xpreprocessor", "@flags"])]
    elif p == "bad_flag_str":
        fl = "@flags"
    elif p == "str_flag_ok":
        fl = "-DFOO=1 -O1"  # string iterated char-by-char in Python!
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


FUNCTIONS = {"byte_compare_local_swap.variants": args}
