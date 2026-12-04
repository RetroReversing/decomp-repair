"""Generators for guarded_call_repairs (tests/module_diff.py): `if (narrow == value) { call(narrow, ...); }` in C with prototypes.
`variants_checked` is `variants` with the pycparser verdict (`_c_subset`) given as the last argument; `variants` is checked too (Rust
hands back whenever the parse would be asked)."""
import random

from decomprepair import guarded_call_repairs as module

NARROW = ["s16", "s16", "s8", "s8", "u8", "u16", "short", "char", "s32"]


def args(rng):
    narrow = rng.choice(NARROW)
    protos = []
    for callee in ("sink", "emit"):
        sig = rng.choice(["s16 a, s32 b", "s16 a, s32 b", "s32 a, s32 b", "s32 a, s32 b", "s32 a, s32 b", "u8 a", "void *p, s32 n", "s32, s32", "s16, s16, s16", "s32 a, ..."])
        protos.append(f"void {callee}({sig});")
    rhs = rng.choice(["3", "0", "12", "100", "3", "7", "(s32) y", "(s32)(y)", "(u8) y", "y", "((s32) z)"])
    cond = rng.choice([f"x == {rhs}"] * 6 + [f"({'x'} == {rhs})", f"w != 0, x == {rhs}", f"w && x == {rhs}", f"x == {rhs} && w", f"x != {rhs}"])
    call_args = rng.choice(["x", "x", "x", "x, 1", "x, 1", "x, x", "x, x", "(s32) x", "x, y", "y, x", "(s8) x", "x + 1", "&x", "w, x"])
    inner = []
    if rng.random() < .4:
        inner.append("    k = x;")
    inner.append(f"    sink({call_args});")
    if rng.random() < .6:
        inner.append(f"    emit({rng.choice(['k', 'k, 2', 'x, k', 'x'])});")
    if rng.random() < .2:
        inner.append("    x = 5;")
    pre = []
    if rhs.find("y") >= 0 and rng.random() < .7:
        pre.append(rng.choice(["  y = 5;", "  y = (s32) 7;", "  y = (void *) 3;", "  y = z;", "  y = 70;"]))
    loops = rng.random() < .1
    body = "\n".join(pre) + "\n  if (" + cond + ") {\n" + "\n".join(inner) + "\n  }\n"
    if loops:
        body = "  while (w) {\n" + body + "  }\n"
    decls = f"  {narrow} x;\n  {rng.choice(['s32', 'int', 's16'])} y;\n  s32 z;\n  s32 w;\n  {rng.choice(['s16', 's32', 'u8'])} k;\n"
    src = "\n".join(protos) + f"\nvoid fn(s32 a) {{\n{decls}" + body + "}\n"
    typedefs = "typedef short s16;\ntypedef int s32;\ntypedef signed char s8;\ntypedef unsigned char u8;\ntypedef unsigned short u16;\n"
    header = rng.choice([typedefs] * 12 + ["", typedefs + "#define M(x) x\n", "typedef short s16;\n", typedefs + "typedef void (*fp)(void);\n"])
    if rng.random() < .1:
        src = src.replace("sink(", "M(", 1)
    if rng.random() < .05:
        src += "#define sink(a) 0\n"
    return [src, rng.choice(["fn"] * 30 + ["gone"]), header, rng.choice(["mips"] * 20 + ["x86", None])]


def checked(rng):
    return args(rng) + [rng.random() < .8]


def _checked(source, name, header, arch, verdict):
    saved = module._c_subset
    module._c_subset = lambda raw: verdict
    try:
        return module.variants(source, name, header, arch)
    finally:
        module._c_subset = saved


FUNCTIONS = {"guarded_call_repairs.variants": args, "guarded_call_repairs.variants_checked": checked}
WRAPPERS = {"guarded_call_repairs.variants_checked": _checked}
