"""Generators for byte_increment_repairs.variants: `p[2] = p[2] + 1;` and `t = p[2]; ...; p[2] = (u8)(t + 1);` on byte pointers declared as parameters,
with typedef'd bytes, casts and offsets, safe and unsafe statements between the load and the store, loops/volatile/directives that refuse."""


def pick(rng, items):
    return rng.choice(items)


def header(rng):
    h = "typedef unsigned char u8;\ntypedef signed char s8;\ntypedef int s32;\ntypedef unsigned int u32;\ntypedef short s16;\n"
    if rng.random() < .2:
        h += "typedef struct R { u8 b; s32 w; } R;\n"
    if rng.random() < .1:
        h += pick(rng, ["#define u8 char\n", "#if 1\n#endif\n", "#define K 2\n", "typedef volatile u8 vu8;\n", "typedef u8 *pb;\n"])
    if rng.random() < .1:
        h = h.replace("typedef unsigned char u8;", "typedef unsigned short u8;")
    return h


def addr(rng):
    return pick(rng, ["p[2]", "p[0]", "q[3]", "*(u8 *)(p + 4)", "((u8 *)p)[1]", "*(s8 *)(p + 1)", "*(u8*)((p + 2) + 1)", "r->b", "*p", "s[1]", "w[1]"])


def src(rng):
    target = addr(rng)
    other = target if rng.random() < .85 else addr(rng)
    shape = pick(rng, ["direct", "direct", "temp", "temp", "temp_branch"])
    cast = pick(rng, ["", "", "(u8)", "(s8)", "(s32)"])
    one = pick(rng, ["1", "1", "1", "2", "1u"])
    decls = pick(rng, ["u8 t;", "u8 t;", "s8 t;", "s32 t;", "u8 t, t2;"]) + "\ns32 n2;\ns32 n3;"
    if shape == "direct":
        body = f"{target} = {cast}({other} + {one});" if cast else f"{target} = {other} + {one};"
    else:
        mid = [pick(rng, ["n2 = n + 1;", "n3 = n2 + n;", "n2 = p[1] + 1;", "use(n);", "n2 = foo(n);", "n2 = n;", "t2 = t;", "t = 5;", "p[0] = 1;", "n2 = r->w;", "*q = 2;", "goto L;\nL:", "n2 = t;"]) for _ in range(rng.randint(0, 3))]
        if shape == "temp_branch":
            mid.insert(rng.randint(0, len(mid)), pick(rng, ["if (n > 2) {\nn2 = 1;\n}", "if (n) {\nn2 = n3;\n} else {\nn3 = 2;\n}", "if (n) {\nuse(n);\n}"]))
        store = f"{target} = {cast}(t + {one});" if cast else f"{target} = t + {one};"
        body = f"t = {other};\n" + "\n".join(mid) + "\n" + store
    if rng.random() < .08:
        body = "while (n) {\n" + body + "\n}"
    if rng.random() < .05:
        body = "volatile s32 vv;\n" + body
    params = pick(rng, ["u8 *p, u8 *q, s32 n, R *r, u8 *s, u8 *w", "u8 *p, s32 n, u8 *q, R *r, u8 *s, u8 *w", "u8 *p, u8 *q, s32 n, R *r, s8 *s, s8 *w", "u8 *p, u8 *q, s32 n, R *r, u8 *s, u8 w"])
    return f"void f({params}) {{\n{decls}\n{body}\n}}\n"


def args(rng):
    return [src(rng), pick(rng, ["f"] * 30 + ["nope"]), header(rng), pick(rng, ["mips"] * 6 + ["ppc", "x86", "arm", None, "sparc"])]


FUNCTIONS = {"byte_increment_repairs.variants": args}
