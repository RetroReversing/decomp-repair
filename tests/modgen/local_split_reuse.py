"""Generators for local_split_reuse.variants: small functions in the four shapes the module's docstring describes (a local holding two
unrelated values, a loop cursor set from a call, a call result used as a store base, a call repeated in a test), mutated."""
from . import common

SPLIT = [
    '''void f(Cam *cam) {
    f32 d;
    s32 n;
    d = g();
    if (d < 1.0f) {
        use(d);
    }
    d = cam->x;
    use2(d);
}
''',
    '''void f(void) {
    s32 x;
    x = a();
    use(x);
    x = b();
    use2(x);
    x = c();
    use3(x);
}
''',
    '''void f(s32 k) {
    s32 x;
    s32 y;
    x = a();
    if (k) {
        x = b();
        use(x);
    }
    use2(y);
}
''',
    '''void f(s32 k) {
    s32 x;
    x = a();
    use(x);
    if (k) {
        x = b();
    } else {
        x = c();
    }
    use2(x);
}
''',
    '''void f(s32 k) {
    s32 x;
    s32 i;
    x = a();
    for (i = 0; i < k; i++) {
        use(x);
        x = b();
    }
}
''',
]
CURSOR = [
    '''void f(void) {
    s32 o;
    s32 end;
    o = first(0);
    end = last(0);
    for (; o <= end; o++) {
        use(o);
    }
}
''',
    '''void f(void) {
    T *o;
    T *end;
    o = first(0);
    end = last(0);
    use(end);
    for (; o != end; o++) {
        use(o);
    }
}
''',
]
BASE = [
    '''void f(s32 a) {
    T *temp;
    M2C_FIELD(get(a), s32 *, 0x9C) = 5;
}
''',
    '''void f(s32 a) {
    T *p;
    U *q;
    *(s32 *)((s8 *)get(a) + 0x9C) = 7;
    M2C_FIELD(get(a + 1), s32 *, 4) = 1;
}
''',
]
TEST = [
    '''void f(f32 x, f32 k) {
    f32 dist;
    s32 n;
    dist = sqrtf(x);
    use(dist);
    if (k < sqrtf(x)) {
        z();
    }
}
''',
    '''void f(f32 x, f32 k) {
    f32 dist;
    dist = sqrtf(x);
    while (k > sqrtf(x)) {
        k -= 1;
    }
    use(dist);
}
''',
]
BASES = SPLIT * 3 + CURSOR * 2 + BASE * 2 + TEST * 2
EDITS = [
    ("    s32 n;\n", ""), ("    s32 n;\n", "    volatile s32 n;\n"), ("d = cam->x;", "d = d + 1;"), ("use(d);", "use(&d);"), ("f32 d;", "f32 d, e;"), ("x = c();", "x = c(x);"), ("use2(x);", "use2(x); goto end;"),
    ("    if (k) {", "    while (k) {"), ("x = b();\n    use2(x);", "x = b();\n    use2(x);\n    x = d();"), ("o <= end", "o <= 4"), ("for (; o", "for (o = 0; o"), ("o = first(0);", "o = first(0); use(o);"),
    ("end = last(0);", "end = last(0); end = 2;"), ("for (; o", "o = 1;\n    for (; o"), ("get(a)", "get(b)"), ("T *temp;", "U *temp;"), ("*(s32 *)", "*(s8 *)"), ("0x9C", "0x9c"), ("= 5;", "= 5; use(a);"),
    ("sqrtf(x)", "sqrtf(y)"), ("k < sqrtf(x)", "k < (dist = sqrtf(x))"), ("dist = sqrtf(x);", "dist = sqrtf(x); dist = 2;"), ("f32 dist;", "s32 dist;"), ("    f32 dist;\n", "    f32 dist;\n    f32 k2;\n"),
    ("void f", "#define X 1\nvoid f"), ("{\n    s32 x;", "{\n    register s32 x;"), ("s32 x;\n", "s32 x = 0;\n"), ("s32 x;", "s32 x[2];"), ("    s32 y;\n", ""), ("x = a();", "x = a(); x = x;"),
    ("use(x);\n    if (k) {", "use(x);\n    if (k) {\n        x = z();"), ("} else {", "} else if (k > 2) {\n        x = e();\n    } else {"), ("i < k", "i < x"),
]
HEADERS = ["", "", "T *get(s32);", "extern U *get(s32);", "extern T get(s32);", "const struct T *get(s32);", "#define get(x) x", "int get(int);"]


def args(rng):
    src = common.mutate(rng, rng.choice(BASES), EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS) if rng.random() < .5 else ""]


FUNCTIONS = {"local_split_reuse.variants": args}
