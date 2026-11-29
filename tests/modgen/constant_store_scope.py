"""Generators for constant_store_scope: functions with scalar locals holding a constant before a member store (`t = 7; p->x = t;`),
a dead earlier local of the same type to reuse, constant indirect stores (`*q = 5;`, `*(s32 *)q = 5;`), nested blocks and loops,
and headers with directives, macros and volatile/const typedefs that make it decline."""

TYPES = ["s32", "s32", "u32", "int", "signed int", "unsigned int", "s16"]
NUMS = ["0", "1", "5", "0x10", "-3", "+7", "100u", "0xFFFFFFFF", "- 2"]


def block(rng, names, depth, n):
    return "".join(stmt(rng, names, depth) for _ in range(n))


def stmt(rng, names, depth):
    v = lambda: rng.choice(names)
    r = rng.random()
    if depth > 2:
        r *= .6
    if r < .22:
        t = v()
        return f"{t} = {rng.choice(NUMS)};\n{rng.choice(['p->x', 'p->y', 'q->z', 'p -> w'])} = {t};\n"
    if r < .30:
        return f"{v()} = {rng.choice(NUMS)};\n"
    if r < .40:
        return f"{v()} = g({rng.randint(0, 3)});\n"
    if r < .50:
        return f"use({v()});\n"
    if r < .58:
        return rng.choice(["*r = 5;\n", "*(s32 *)r = 0x10;\n", "*(u8 *) r = 1;\n", "*r = -4;\n", "*(s16 *)r = 3;\n", "*r = v;\n"])
    if r < .64:
        return f"{v()} = {v()} + 1;\n"
    if r < .68:
        return "foo(&" + v() + ");\n"
    if r < .84:
        s = f"if ({v()}) {{\n" + block(rng, names, depth + 1, rng.randint(1, 3)) + "}"
        if rng.random() < .4:
            s += " else {\n" + block(rng, names, depth + 1, rng.randint(1, 2)) + "}"
        return s + "\n"
    if r < .92:
        return f"while ({v()}) {{\n" + block(rng, names, depth + 1, rng.randint(1, 3)) + "}\n"
    if r < .96:
        return "do {\n" + block(rng, names, depth + 1, 2) + f"}} while ({v()});\n"
    return rng.choice(["goto end;\n", "end:\n", "return;\n", "(*r) = 3;\n", "r[0] = 3;\n"])


def function(rng):
    names = rng.sample(["a", "b", "c", "d", "tmp", "x1"], rng.randint(2, 5))
    ty = rng.choice(TYPES)
    decls = "".join(f"{ty if rng.random() < .85 else rng.choice(TYPES)} {n};\n" for n in names)
    if rng.random() < .1:
        decls += "volatile s32 vv;\n"
    if rng.random() < .1:
        decls += f"{ty} {names[0]};\n"
    first = "".join(f"{n} = g({i});\nuse({n});\n" for i, n in enumerate(names) if rng.random() < .6)
    return f"void f(Obj *p, Obj *q, s32 *r, s32 v) {{\n{decls}{first}" + block(rng, names, 0, rng.randint(2, 7)) + "}\n"


HEADERS = ["", "", "", "", "", "#define K 3\n", "#define s32 int\n", "#define LONG(x) \\\n  ((x) + 1)\n", "typedef const int cint;\n", "typedef volatile int vint;\n",
           "#define tmp 1\n", "#define use(x) (x)\n", "#define p q\n", "#define __LINE__ 1\n", "# if 1\n# endif\n", "const s32 k;\n", "#define r a\n"]


def args(rng):
    src = function(rng)
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    header = rng.choice(HEADERS)
    if rng.random() < .25:
        src = header + src
        header = rng.choice(HEADERS[:6])
    return [src, "f" if rng.random() < .97 else "g", header]


FUNCTIONS = {"constant_store_scope.variants": args}
