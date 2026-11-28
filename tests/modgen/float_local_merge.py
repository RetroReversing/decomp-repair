"""Generators for float_local_merge (tests/module_diff.py): float locals whose lives may be disjoint, mutated."""
from .common import mutate

SOURCE = '''f32 dot(f32 *, f32 *);
f32 f(f32 *p, f32 *q, f32 *r, s32 n) {
    s32 i;
    f32 best;
    f32 d1, d2, e1, e2;

    best = 0.0f;
    for (i = 0; i < n; i++) {
        d1 = dot(p, q);
        d2 = dot(p, r);
        if (d1 >= 0.0f && d2 < 0.0f) {
            e1 = dot(q, r);
            e2 = dot(r, q);
            if (e1 >= 0.0f && e2 >= 0.0f) {
                best = e1 + d1;
            }
        }
    }
    return best;
}
'''
PITCH = '''f32 g(f32 x) {
    f32 a;
    f32 b;
    f32 c;
    f64 w;
    f64 z;
    a = x;
    b = a + 1.0f;
    c = foo(b);
    w = c;
    z = w * 2.0;
    return z + c;
}
'''
EDITS = [
    ("f32 d1, d2, e1, e2;", "f32 d1;\n    f32 d2;\n    f32 e1;\n    f32 e2;"), ("f32 d1, d2, e1, e2;", "float d1, d2, e1, e2;"), ("f32 d1, d2, e1, e2;", "f32 d1, d2, e1, e2, e3;"),
    ("e2 = dot(r, q);", "e2 = d2 + 1.0f;"), ("e1 = dot(q, r);", "e1 = d1 + 1.0f;"), ("d2 = dot(p, r);", "d2 = e1;"), ("best = e1 + d1;", "best = e1 + d2;"),
    ("best = e1 + d1;", "best = &e1;"), ("    f32 best;\n", "    f32 best;\n    f32 *pp;\n"), ("e2 = dot(r, q);", "e2 = dot(&e1, q);"),
    ("for (i = 0; i < n; i++) {", "while (i < n) {"), ("for (i = 0; i < n; i++) {", "do {"), ("    }\n    return", "    } while (i);\n    return"),
    ("    best = 0.0f;", "    e1 = 1.0f;\n    best = 0.0f;"), ("    return best;", "    return best + e2;"), ("    f32 best;\n", "    f64 best;\n"),
    ("        if (d1", "        {\n        f32 q2;\n        q2 = d1;\n        }\n        if (d1"), ("f32 d1, d2", "f32 d1 = 0, d2"), ("f32 d1, d2", "f32 *d1, d2"),
    ("    b = a + 1.0f;", "    b = 2.0f;"), ("    c = foo(b);", "    c = foo(a);"), ("    w = c;", "    w = a;"), ("    z = w * 2.0;", "    z = 3.0;"),
    ("    return z + c;", "    return z + a + w;"), ("    f32 a;\n", "    f32 a, b2;\n"), ("    a = x;", "    a = x;\n    while (a) { a = b; }"),
]


def args(rng):
    base = rng.choice([SOURCE, SOURCE, PITCH])
    src = mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["f" if base is SOURCE else "g"] * 15 + ["h"])]


FUNCTIONS = {"float_local_merge.variants": args}
