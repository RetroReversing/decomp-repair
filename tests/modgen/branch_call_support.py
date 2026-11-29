"""Generators for branch_call_support: facts, pure, call, prototype and local_expression. The Python objects (a view and a flow)
cross the wire through the WRAPPERS below, which answer in the spellings of rust/src/modules/branch_call_support.rs."""
from decomprepair import branch_call_support as m
from decomprepair.csource import _blank
from modgen.local_flow import encode

TYPES = ["int", "int", "unsigned int", "long", "unsigned", "long", "s32", "u8", "char", "word", "short"]
ARCHES = ["mips", "mips", "mips", "arm", "ppc", "x86", None]


def stmt(rng, names, depth):
    v = lambda: rng.choice(names)
    r = rng.random()
    if depth > 2:
        r *= .5
    if r < .2:
        return f"{v()} = {rng.choice(['1', 'foo(1)', 'a + b', 'g_x'])};"
    if r < .4:
        return rng.choice(["foo(%s, %s);", "r = bar(%s, %s);", "baz(%s);" , "x_1 = foo(%s, 2);"]).replace("%s, %s", f"{v()}, {v()}").replace("%s", v())
    if r < .46:
        return f"{v()}++;"
    if r < .5:
        return "return;"
    body = lambda: "{\n" + "".join("        " + stmt(rng, names, depth + 1) + "\n" for _ in range(rng.randint(1, 2))) + "    }"
    if r < .7:
        return f"if ({v()}) {body()}" + (f" else {body()}" if rng.random() < .4 else "")
    if r < .8:
        return f"while ({v()}) {body()}"
    if r < .85:
        return "struct S { s32 q; } w;"
    if r < .9:
        return f"foo(&{v()});"
    return f"for ({v()} = 0; {v()} < 3; {v()}++) {body()}"


def source(rng):
    names = rng.sample(["x_1", "x_2", "r", "i", "tmp", "p"], rng.randint(2, 5))
    decl = "".join(f"    {rng.choice(TYPES)} {n}{rng.choice(['', '', ' = 0', ' = a'])};\n" for n in names)
    if rng.random() < .3:
        decl += f"    {rng.choice(['s32', 'u8'])} *ptr;\n"
    body = "".join("    " + stmt(rng, names, 0) + "\n" for _ in range(rng.randint(2, 8)))
    sig = rng.choice(["int a, int b", "unsigned a, char b", "int a, char *b", "void", "long a, int *b", "int a, int b", "s32 a, s32 b"])
    pre = rng.choice(["", "", "", "", "", "typedef int word;\n", "typedef short word;\n", "typedef long long word;\n", "#define word int\n", "#define foo(x) x\n"])
    src = f"{pre}void func({sig}) {{\n{decl}{body}}}\n"
    r = rng.random()
    if r < .04:
        src = src.replace("{\n", "{\n    volatile s32 vv;\n", 1)
    elif r < .06:
        src = "# 1 \"x.c\"\n" + src
    elif r < .08:
        src = src.replace("{\n", "{\n    asm(\"nop\");\n", 1)
    elif r < .1:
        src = src.replace("x_1", "x_1", 1).replace("    ", "    s32 x_1;\n    ", 1)
    return src, names


def header(rng):
    return rng.choice(["", "", "s32 foo(s32 a, s32 b);\nvoid baz(u8 *p);\n", "#define bar(x, y) x\n", "typedef int word;\n", "s32 foo(s32 a);\n"])


def pure_text(rng, names=()):
    if names and rng.random() < .75:
        pool = list(names) + ["a", "b"]
        v = lambda: rng.choice(pool)
        return rng.choice([f"{v()} + {v()}", v(), f"({v()} & 0xFF) + 1", f"{v()} * 2 - {v()}", f"foo({v()})", f"(s32) {v()}", f"{v()} + ptr", f"{v()} >> 2",
                           f"{v()} + {v()} + 1", f"-{v()}", f"{v()} + bar", "ptr", "foo", f"{v()} < {v()}", f"unsigned {v()}"])
    return rng.choice(["a + b", "a", "x_1 & 0xFF", "foo(a)", "a->b", "*p", "a, b", "a = b", "a++", "-a", "(a + b) * 2", "a * *p", "&a", "a ? b : c",
                       "", "  ", "a < b", "a >> 2", "(s32) a", "x_1 - -x_2", "a[1]", "~a", "word", "1 + 2", "p + 1", "a % 3", "a b"])


def facts_w(source_, name, header_, arch):
    r = m.facts(source_, name, header_, arch)
    if r is None:
        return None
    part, flow, scalars = r
    return (part.opening, part.end, encode(flow), list(scalars.items()))


def call_w(source_, name, header_, arch):
    r = m.facts(source_, name, header_, arch)
    if r is None:
        return None
    part, flow, _ = r
    return [m.call(part, node) for node in flow.nodes]


def expr_w(source_, name, header_, arch, text, arithmetic):
    r = m.facts(source_, name, header_, arch)
    if r is None:
        return None
    part, _, scalars = r
    return m.local_expression(text, part, scalars, _blank(header_ + "\n" + source_), arch, arithmetic=arithmetic)


def protos(rng):
    names = ["foo", "bar", "baz"]
    params = rng.choice(["s32 a, s32 b", "s32, s32", "void", "u8 *p", "char *s, int n", "int", "word w", "...", "s32 a, ...", "struct T *t", "const char *c",
                         "unsigned int u, u8 b", "", "s32 (*f)(s32)", "s32 a, s32 b", "u8 *", "short x, unsigned char y", "word *w", "int unsigned"])
    ret = rng.choice(["void", "s32", "u8 *", "int", "static int", "word", "unsigned int"])
    out = []
    for _ in range(rng.randint(1, 3)):
        n = rng.choice(names)
        p = params if rng.random() < .7 else rng.choice(["s32 a, s32 b", "s32 x, s32 y", "int", "u8 *p", "s32, s32"])
        r_ = ret if rng.random() < .8 else "s32"
        out.append(f"{rng.choice(['', '', 'extern '])}{r_} {n}({p});")
    pre = rng.choice(["", "", "typedef int word;\n", "#define foo(x) x\n", "typedef unsigned char u8;\n"])
    return pre + "\n".join(out) + rng.choice(["", "\nint z = 1;\n", "\n{ foo(1); }\n"])


def g_facts(rng):
    return [source(rng)[0], rng.choice(["func"] * 20 + ["nope"]), header(rng), rng.choice(ARCHES)]


def g_call(rng):
    return g_facts(rng)


def g_expr(rng):
    src, names = source(rng)
    return [src, rng.choice(["func"] * 20 + ["nope"]), header(rng), rng.choice(ARCHES), pure_text(rng, names), rng.random() < .4]


FUNCTIONS = {"branch_call_support.facts": g_facts, "branch_call_support.pure": lambda rng: [pure_text(rng, ["x_1", "p", "r"])],
             "branch_call_support.call": g_call, "branch_call_support.local_expression": g_expr,
             "branch_call_support.prototype": lambda rng: [protos(rng), rng.choice(["foo", "foo", "bar", "baz", "qux"]), rng.choice(ARCHES)]}
WRAPPERS = {"branch_call_support.facts": facts_w, "branch_call_support.call": call_w, "branch_call_support.local_expression": expr_w}
