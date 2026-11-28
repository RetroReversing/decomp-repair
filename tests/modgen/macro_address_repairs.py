"""Generators for macro_address_repairs: byte-load macros (`(*(T*)((u8*)(b)+(o)))`), a nested use `OUT(IN(base, 4), idx)`."""
import random
from .wave3_m_common import func

BYTES = ["char", "unsigned char", "u8", "s8", "signed char"]
OUTS = ["u8*", "char*", "unsigned char*", "s16*", "int*", "u32*", "unsigned int*", "u8**", "short*"]
ARCHES = ["mips"] * 12 + [ "ppc", "x86", "arm", None, "sparc"]
FLAGS = [["-mgp32"]] * 6 + [["-m32"]] * 6 + [ ["-mabi=32", "-O2"], [], ["-mgp32", "-m64"], ["-O1"]]


def macro(rng, name, outer):
    byte = rng.choice(["char", "unsigned char", "u8", "s8", "signed char", "char", "u8", "char", "char", "short"])
    cast = rng.choice(["u8**", "char**", "s8**", "char**", "u8**", "u8*"]) if not outer else rng.choice(OUTS)
    if rng.random() < .1:
        return f"#define {name}(b, o) (*({cast})(({byte}*)(b)+(o)))"
    p = rng.choice([("b", "o"), ("b", "o"), ("p", "i"), ("b", "b")] + [("b", "o")] * 6)
    body = f"(*({cast})(({byte}*)({p[0]})+({p[1]})))"
    if rng.random() < .1:
        body = body.replace("+", " + ")
    if rng.random() < .05:
        body += " + 1"
    return f"#define {name}({p[0]}, {p[1]}) {body}"


def variants(rng):
    outer, inner = "LOAD", "PTR"
    defs = [macro(rng, inner, False), macro(rng, outer, True)]
    if rng.random() < .03:
        defs.append(f"#define {rng.choice([outer, 'OTHER'])}(a, b) (a)")
    if rng.random() < .5:
        defs.reverse()
    base_t = rng.choice(["char *", "u8 *", "char*", "unsigned char *", "char *", "char *", "u8 *", "int *", "char **"])
    idx_t = rng.choice(["int", "s32", "unsigned int", "int", "int", "int", "s16", "u8"])
    n = rng.choice(["4", "0x10", "8", "x"])
    uses = []
    for _ in range(rng.randint(1, 3)):
        call = f"{outer}({inner}(base, {n}), idx)"
        uses.append(rng.choice(["    r = %s;", "    r += %s;", "    foo(%s);", "    return %s;"]) % call)
    body = f"    {base_t}base;\n    {idx_t} idx;\n    int r;\n" + "\n".join(uses)
    if rng.random() < .03:
        body = "    volatile int q;\n" + body
    name = "func_80001234"
    src = "\n".join(defs) + "\n" + func(rng, body, name)
    header = rng.choice(["typedef unsigned char u8;\ntypedef signed char s8;\ntypedef short s16;\ntypedef int s32;\n"] * 20 + ["", "", "", "#define OTHER 1\n", "#define LOAD(a, b) 0\n", "typedef unsigned char u8;\ntypedef short s16;\n", "#define int long\n"])
    if rng.random() < .1:
        src = src.replace("#define", "#if X\n#define", 1)
    return [src, name if rng.random() < .97 else "nothere", rng.choice(ARCHES), rng.choice(FLAGS), header]


FUNCTIONS = {"macro_address_repairs.variants": variants}
