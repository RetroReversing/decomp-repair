"""Generators for structure_return_repairs (tests/module_diff.py): `void f(Rec *out, ...) { Rec v; ...; *out = v; }` with a typedef.
The sound shape is built most of the time, with one of its conditions broken in about a third of the cases."""
from . import common

NAME = "func_80001234"
BREAKS = ["typedef", "sig", "decl", "mid", "last", "pre", "header", "recursive", "name", "garbage"]


def variants(rng):
    rec, out, val = rng.choice(["Rec", "Vec3", "Pair"]), rng.choice(["out", "dst", "r"]), rng.choice(["v", "tmp", "result"])
    args = rng.choice(["s32 a", "s32 a, s32 b", "", "void", " s32 a ", "s32 *p"])
    typedef = rng.choice([f"typedef struct {{ s32 x; s32 y; }} {rec};\n", f"typedef struct Tag {{ f32 a; }} {rec};\n",
                          f"typedef struct {rec} {{ f32 a; }} {rec};\n"])
    sig = rng.choice([f"void {NAME}({rec} *{out}, {args})", f"void  {NAME} ( {rec}*{out},{args} )\n"])
    decl = f"    {rec} {val};\n"
    mid = rng.choice(["    " + val + ".x = a;\n", "", "    foo(a);\n"])
    last = f"    *{out} = {val};\n"
    pre, header, call, name = "", "", "", NAME
    broke = rng.choice(BREAKS) if rng.random() < .35 else None
    if broke == "typedef":
        typedef = rng.choice([f"struct {rec} {{ s32 x; }};\n", "", f"typedef struct {{ s32 x; }} Other;\n", f"typedef struct {rec};\n"])
    elif broke == "sig":
        sig = rng.choice([f"s32 {NAME}({rec} *{out}, {args})", f"void {NAME}({rec} {out}, {args})", f"void {NAME}({rec} *{out})", f"void {NAME}({rec} *{out}, f(x))"])
    elif broke == "decl":
        decl = rng.choice(["", f"    {rec} other;\n"])
    elif broke == "mid":
        mid = rng.choice(["    asm(\"nop\");\n", "    return;\n", "    " + out + "->x = 1;\n", "    volatile int q;\n", f"    *{out} = 1;\n"])
    elif broke == "last":
        last = rng.choice([f"    *{out} = other;\n", f"    {out}->x = {val};\n", ""])
    elif broke == "pre":
        pre = rng.choice(["#define " + rec + " int\n", "#define " + out + " 1\n"])
    elif broke == "header":
        header = rng.choice(["#define " + val + " 2\n", f"{rec} {NAME}(void);\n"])
    elif broke == "recursive":
        call = f"    {NAME}(0);\n"
    elif broke == "name":
        name = "other_fn"
    elif broke == "garbage":
        sig = common.c_text(rng, 3)
    src = typedef + pre + sig + " {\n" + decl + mid + call + last + "}\n" + rng.choice(["", "void other(void) {}\n"])
    if rng.random() < .3:
        header = header or typedef
    return [src, name, header]


FUNCTIONS = {"structure_return_repairs.variants": variants}
