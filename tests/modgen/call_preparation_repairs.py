"""Generators for call_preparation_repairs: calls with an aggregate parameter (dispatch), adjacent scalar assignments feeding a call
(bundles), adjacent `obj.field = value;` stores feeding a call (field_bundles), plus decoys (macros, qualifiers, missing or
non-void prototypes, indirect storage, repeated writes)."""

ARCHES = ["mips"] * 12 + ["ppc", "x86", "arm", None]
RECORDS = ["typedef struct { s32 a; s32 b; } Rec;\n", "typedef struct S { s32 a; u8 b[4]; } Rec;\n", "typedef struct { s32 a; s32 *p; } Rec;\n",
           "typedef struct { s32 a; } Rec;\n", "typedef union { s32 a; } Rec;\n"]
PROTOS = ["void f(Rec, s32);\n", "void f(Rec, s32);\nvoid g(s32, s32);\nvoid h(s32, s32, s32);\n",
          "void f(Rec, s32);\nvoid g(s32, s32);\nvoid h(s32, s32, s32);\nvoid k(Rec, Rec);\n", "void g(s32, s32);\n",
          "s32 g(s32, s32);\n", "void g(s32, s32);\nvoid g(s32, s32);\n", "void f(Rec *r, s32);\nvoid g(s32, s32);\n", "void f(Rec r, s32 x);\nvoid g(s32 a, s32 b);\n"]


FULL = "void f(Rec, s32);\nvoid g(s32, s32);\nvoid h(s32, s32, s32);\nvoid k(Rec, Rec);\n"
PROTOS = [FULL] * 12 + PROTOS
RECORDS = RECORDS[:1] * 6 + RECORDS


def pick(rng, xs):
    return rng.choice(xs)


def statements(rng):
    kinds = [
        ("dispatch", "    Rec r;\n    s32 x;\n    x = 1;\n    f(r, x);\n"),
        ("dispatch", "    Rec r;\n    s32 x;\n    f(r, 3);\n"),
        ("dispatch", "    Rec r[2];\n    s32 x;\n    f(r[0], x);\n"),
        ("dispatch", "    Rec r;\n    Rec q;\n    k(r, q);\n"),
        ("bundle", "    s32 x;\n    s32 y;\n    x = a + 1;\n    y = b * 2;\n    g(x, y);\n"),
        ("bundle", "    s32 x;\n    s32 y;\n    s32 z;\n    x = a + 1;\n    y = b;\n    z = a - b;\n    h(x, y, z);\n"),
        ("bundle", "    s32 x;\n    s32 y;\n    x = a + 1;\n    y = x;\n    g(x, y);\n"),
        ("bundle", "    s32 x;\n    x = a;\n    x = b;\n    g(x, b);\n"),
        ("bundle", "    s32 x;\n    s32 y;\n    x = a;\n    y = *p;\n    g(x, y);\n"),
        ("bundle", "    s32 x;\n    s32 y;\n    x = a;\n    if (b) { y = 1; }\n    g(x, y);\n"),
        ("field", "    Rec r;\n    s32 v;\n    v = a;\n    r.a = v;\n    f(r, b);\n"),
        ("field", "    Rec r;\n    s32 v;\n    s32 w;\n    r.a = v;\n    r.b = w;\n    h(v, w, 1);\n"),
        ("field", "    Rec r;\n    s32 v;\n    r.a = v;\n    g(v, a);\n"),
        ("field", "    Rec r;\n    s32 v;\n    r.a = v;\n    f(r, v);\n"),
        ("field", "    Rec r;\n    s32 v;\n    r.zz = v;\n    g(v, a);\n"),
        ("field", "    Rec r;\n    Rec q;\n    s32 v;\n    q.a = v;\n    r.a = v;\n    g(v, a);\n"),
    ]
    return pick(rng, kinds)[1]


def source(rng):
    body = statements(rng)
    r = rng.random()
    if r < .04:
        body = "    volatile s32 vv;\n" + body
    elif r < .07:
        body = "    asm(\"nop\");\n" + body
    elif r < .1:
        body = body.replace("g(", "(g)(", 1)
    elif r < .13:
        body = body.replace("x", "xx", 1)
    pre = pick(rng, [""] * 12 + ["#define g(a, b) a\n", "#define x 3\n", "#define a 1\n"])
    sig = pick(rng, ["s32 a, s32 b", "s32 a, s32 b", "s32 a, s32 *p, s32 b", "void"])
    if "*p" in body and "*p" not in sig:
        sig = "s32 a, s32 *p, s32 b"
    src = f"{pre}void func({sig}) {{\n{body}}}\n"
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return src


def args(rng):
    header = pick(rng, RECORDS) + pick(rng, PROTOS)
    if rng.random() < .95:
        header = "typedef int s32;\ntypedef unsigned char u8;\n" + header
    if rng.random() < .03:
        header = "#define Rec int\n" + header
    return [source(rng), "func" if rng.random() < .97 else "other", header, pick(rng, ARCHES)]


FUNCTIONS = {
    "call_preparation_repairs.variants": args,
    "call_preparation_repairs.dispatch": args,
    "call_preparation_repairs.bundles": args,
    "call_preparation_repairs.field_bundles": args,
    "call_preparation_repairs.explanation": args,
}
