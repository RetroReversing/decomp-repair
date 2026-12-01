"""Generators for post_call_capture_repairs (tests/module_diff.py): `s32 v = (u8) c;` followed by a call that takes `v`."""

TYPEDEFS = "typedef short s16;\ntypedef int s32;\ntypedef signed char s8;\ntypedef unsigned char u8;\ntypedef unsigned short u16;\n"


def args(rng):
    narrow = rng.choice(["u8", "u8", "s8", "s16", "u16", "u8", "s8"] * 3 + ["s32"])
    wide = rng.choice(["s32", "s32", "s32", "int", "u32", "s16", "s32"])
    operand_decl = rng.choice([f"  {narrow} c;", f"  {narrow} c = 1;", "  s32 c;", "  c2 = 3;"] if rng.random() < .1 else [f"  {narrow} c;"] * 3)
    cast = rng.choice([f"({narrow})", f"({narrow}) ", "(u8)"])
    middle = rng.choice([""] * 20 + ["  s32 *q;\n", "  s32 t;\n", "  x = 1;\n", "  f(2);\n", "  volatile s32 z;\n", "  u8 c2;\n"], )
    arglist = rng.choice(["v", "v, 1", "1, v", "1, 2, v", "v, x"] * 4 + ["v, v", "v + 1", "v, x++", "v, g(1)", "(v)", "v, x = 2", "&v"])
    callee = rng.choice(["show", "show", "go"] * 5 + ["if"])
    pre = rng.choice([""] * 12 + ["  show(1);\n", "  while (x) {\n"])
    post = "  }\n" if pre.startswith("  while") else ""
    extra = rng.choice([""] * 20 + ["  c = 2;\n", "  s32 v;\n"])
    src = f"void h(s32 x) {{\n{operand_decl}\n{pre}  {wide} v = {cast} c;\n{middle}{extra}  {callee}({arglist});\n{post}  x = v;\n}}\n"
    if rng.random() < .03:
        src = "#define show(a) (a)\n" + src
    if rng.random() < .8:
        src = src.rstrip("\n")
    header = rng.choice([TYPEDEFS] * 14 + ["", "#define v 1\n", "typedef int s32;\n"])
    return [src, rng.choice(["h"] * 30 + ["z"]), header, rng.choice(["mips"] * 8 + ["x86", "arm", None, "m68k"])]


FUNCTIONS = {"post_call_capture_repairs.variants": args}
