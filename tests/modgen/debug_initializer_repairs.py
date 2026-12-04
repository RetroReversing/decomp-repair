"""Generators for debug_initializer_repairs: functions with runs of 2-5 consecutive simple assignments (some to private locals,
some address-of, some floats), repeated float literals, calls/macros/comments/#line that make the group decline, and a -g flag list."""

FLAGS = [["-g"], ["-g2"], ["-g3"], ["-g1", "-O2"], ["-g", "-g0"], ["-g0", "-g2"], [], ["-O2"], ["-g3", "-g0"], ["-G0", "-g"], ["-gstabs"], ["-g", "-O1", "-mips2"]]
TYPES = ["s32", "float", "f32", "char", "u8", "s16", "double", "Foo *"]
LITS = ["1.0f", "2.5f", "0.5f", "3.f", "1e3f", "7.25F", "2.5f"]


def pick(rng, items):
    return rng.choice(items)


def rhs(rng, names):
    r = rng.random()
    if r < .3:
        return pick(rng, LITS)
    if r < .45:
        return str(rng.randint(0, 9))
    if r < .6:
        return "&" + pick(rng, names)
    if r < .72:
        return pick(rng, names) + " + 1"
    if r < .8:
        return pick(rng, ["p->x", "arr[1]", "*(s32 *)q", "g(2)", "K", "(char) 3"])
    return pick(rng, names)


def function(rng):
    names = rng.sample(["a", "b", "c", "d", "e", "f1", "g1"], rng.randint(3, 6))
    tys = {n: pick(rng, TYPES) for n in names}
    decls = "".join(f"{tys[n]} {n};\n" for n in names)
    if rng.random() < .1:
        decls += f"{pick(rng, TYPES)} {names[0]};\n"
    body = ""
    for _ in range(rng.randint(1, 3)):
        run = rng.randint(1, 5)
        for _ in range(run):
            body += f"{pick(rng, names)} = {rhs(rng, names)};\n" if rng.random() < .5 else f"{names[rng.randint(0, len(names) - 1)]} = {rhs(rng, names)};" + pick(rng, ["\n", " ", "\n    "])
        if rng.random() < .5:
            body += pick(rng, ["use(a);\n", "if (x) {\n" + "".join(f"{pick(rng, names)} = {rhs(rng, names)};\n" for _ in range(rng.randint(1, 3))) + "}\n",
                               "foo(1.0f, 2.5f);\n", "x = 2.5f * 1.0f;\n", "y = 3.5f;\n", "// note\n", "/* c */\n", "{\n}\n"])
    return f"void f(int x, Foo *p, s32 *q) {{\n{decls}{body}}}\n"


HEADERS = ["", "", "", "", "#define K 3\n", "#define a 1\n", "#define LINE __LINE__\n", "typedef volatile float vf;\n", "typedef f32 f32v;\n", "Foo *g(int);\n", "#define __repair_float_constant 1\n"]


def args(rng):
    src = function(rng)
    r = rng.random()
    if r < .04:
        src = src.replace("}", "", 1)
    elif r < .08:
        src = src.replace("\n", "\n#line 5\n", 1)
    elif r < .1:
        src = src.replace(";\n", "; \\\n", 1)
    elif r < .12:
        src = src.replace("x = 2.5f", "x = __LINE__", 1)
    elif r < .14:
        src = "volatile int vv;\n" + src
    return [src, "f" if rng.random() < .97 else "g", pick(rng, FLAGS), pick(rng, HEADERS)]


FUNCTIONS = {"debug_initializer_repairs.variants": args}
