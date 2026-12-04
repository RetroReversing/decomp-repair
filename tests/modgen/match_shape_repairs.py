"""Generators for match_shape_repairs: arithmetic added to a call result, an array-element store through a typed record, and
a repeated `(u16)(x + N)` conversion."""

TYPES = ["int", "s32", "u32", "unsigned int", "signed int", "u8", "s16"]


def args(rng):
    name = rng.choice(["f", "func_80001000"])
    ty = rng.choice(TYPES[:5] + TYPES[:3])
    decls = [f"    {ty} x;"]
    if rng.random() < .8:
        decls.append(f"    {rng.choice(['u32', 'int', 'u16'])} y;")
    ptr = rng.choice(["Elem", "Elem", "Elem", "Other"])
    if rng.random() < .7:
        decls.append(f"    {ptr} *e;")
    if rng.random() < .15:
        decls.append("    u8 *p;")
    stmts = []
    for _ in range(rng.randint(1, 5)):
        k = rng.random()
        v = rng.choice(["x", "x", "x", "y"])
        if k < .25:
            lhs = rng.choice(["y", "y", "t[2]", "z", "y ", "if (c) y", "y +"])
            stmts.append(f"    {lhs} = ({v} {rng.choice(['+', '-'])} {rng.choice(['1', '0x10', '5U'])}) + {rng.choice(['get', 'get', 'FOO'])}();")
        elif k < .5:
            stmts.append(f"    s->arr[{rng.choice(['0', 'i', '3'])}].{rng.choice(['a', 'b'])} = {rng.choice(['x', 'x + 1', 'g()', '5', 'y = 3'])};")
        elif k < .75:
            stmts.append(f"    h((u16)({v} + 4), (u16)({v} + 4));" if rng.random() < .6 else f"    h((unsigned short)({v} + 4));")
            if rng.random() < .3:
                stmts.append(f"    {v} = 1;")
        elif k < .85:
            stmts.append("    while (c) {")
            stmts.append(f"        s->arr[1].a = {rng.choice(['x', '2'])};")
            stmts.append("    }")
        else:
            stmts.append(rng.choice(["    if (c) {", "    }", "    k();", "    return;", "    z = 1;"]))
    body = "\n".join(decls + stmts)
    src = f"void {name}(S *s, int c) {{\n{body}\n}}\n"
    header = ""
    if rng.random() < .85:
        header += "typedef struct { int a; int b; } Elem;\n"
        if rng.random() < .1:
            header = header.replace("int a;", "volatile int a;")
        header += rng.choice(["typedef struct { Elem arr[4]; } S;\n"] * 4 + ["typedef struct { Other arr[4]; } S;\n", "typedef struct { volatile Elem arr[4]; } S;\n"])
        if rng.random() < .3:
            header += "typedef struct { int q; } Other;\n"
    if rng.random() < .1:
        header += rng.choice(["#define get get2\n", "#define FOO bar\n", "#define x 5\n"])
    if rng.random() < .03:
        src = src.replace("int c", "volatile int c")
    return [src, name if rng.random() < .96 else "g", header if rng.random() < .97 else "none"]


FUNCTIONS = {"match_shape_repairs.variants": args}
