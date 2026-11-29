"""Generators for pointer_capture_repairs: byte-pointer captures `p = (char *)tbl[K];` followed by `p = p + n;` while a dead typed pointer exists."""
from decomprepair import pointer_capture_repairs as _m

HEADER = """extern S *tbl[4];
extern struct T *other[2];
extern char *chars[3];
typedef unsigned char u8;
typedef unsigned int u32;
typedef int s32;
"""


def capture(rng, dst, i):
    typ = rng.choice(["char *", "char *", "u8 *", "unsigned char *", "s8 *"])
    cast = typ.strip() if rng.random() < .85 else rng.choice(["char *", "int *", "char*"])
    table = rng.choice(["tbl"] * 8 + ["other", "chars", "arr"])
    index = rng.choice(["0", "1", "2", "3", "0x1", "4", "7", "010", "0x10"])
    lines = [f"    {dst} = ({cast}){table}[{index}];"]
    for _ in range(rng.choice([0, 0, 1, 1, 2])):
        lines.append("    " + rng.choice([f"x{i} = 1;", f"x{i} = 0x20;", "y = 3;", f"x{i} = 7u;", f"x{i} = 1;", "w = 0;"] * 3 + ["g();", f"x{i} = x{i} + 1;"]))
    lines.append("    " + rng.choice([f"{dst} = {dst} + 8;"] * 6 + [f"{dst} = {dst} + w;", f"{dst} = foo({dst});", f"{dst} = {dst} + 0x10 + {dst}[0];", f"{dst} = 5;", f"use({dst});", f"{dst} += 4;"]))
    return typ, lines


def args(rng):
    names = ["p", "q"]
    decls, body = [], []
    typ0, lines0 = capture(rng, "p", 0)
    decls.append(f"    {typ0}p;")
    body += lines0
    if rng.random() < .6:
        typ1, lines1 = capture(rng, "q", 1)
        decls.append(f"    {typ1}q;")
        body += lines1
    r1 = rng.choice(["r1", "r1", "r1", "r2"])
    decls.append(f"    {rng.choice(['S *'] * 10 + ['struct T *', 'char *'])}{r1};")
    if rng.random() < .5:
        decls.append("    S *r2;" if r1 == "r1" else "    S *r1;")
    decls.append("    s32 x0;\n    s32 x1;\n    s32 y;\n    s32 w;")
    pre = []
    if rng.random() < .9:
        pre.append(f"    {r1} = (S *)tbl[0];")
        pre.append(rng.choice([f"    use({r1});"] * 4 + [f"    use({r1}->v);"]))
    if rng.random() < .15:
        body.insert(0, f"    {r1} = tbl[1];")
    post = rng.choice(["", "", "", "", "    use(p);\n", f"    use({r1});\n"])
    src = "void f(S *arg) {\n" + "\n".join(decls) + "\n" + "\n".join(pre + body) + "\n" + post + "}\n"
    r = rng.random()
    if r < .06:
        src = src.replace("{\n", "{\n    volatile int v;\n", 1)
    elif r < .1:
        src = src.replace("char *p;", "const char *p;")
    elif r < .13:
        src = src.replace("use(", "&p; use(", 1)
    header = rng.choice([HEADER] * 8 + [HEADER.replace("extern S *tbl[4];", "extern S *tbl[2];"), HEADER + "#define x0 2\n", "", HEADER + "#if 1\n#endif\n", HEADER.replace("typedef unsigned char u8;", "typedef signed int u8;"),
                                              HEADER + "#define use(x) ((x) + (x))\n"])
    return [src, "f" if rng.random() < .97 else "g", header]


FUNCTIONS = {"pointer_capture_repairs.variants": args}
