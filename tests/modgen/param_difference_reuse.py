"""Generators for param_difference_reuse: an interpolation with float differences and reciprocals, sometimes with the shared-return shape."""

SOURCE = '''f32 mix(f32 a, f32 b, f32 lo, f32 hi) {
    f32 d;
    f32 e;
    f32 r;
    f32 num;
    f32 den;

    d = lo - a;
    e = hi - b;
    if (d == 0.0f) {
        if (a != b) {
            num = a + b;
            if (num != 0.0f) {
                return num;
            }
            goto block_4;
        }
        goto block_4;
    }
    r = 1.0f / d;
    if (e != 0.0f) {
        num = r * e;
        den = r + e;
        goto block_9;
    }
    if (a == b) {
        num = e - r;
        den = e + r;
block_9:
        return num / den;
    }
block_4:
    return 0.5f;
}
'''

SIMPLE = '''f32 interp(f32 x0, f32 x1, f32 t) {
    f32 d;
    f32 r;
    d = x1 - x0;
    if (d == 0.0f) {
        return 0.0f;
    }
    r = 1.0f / d;
    return t * r;
}
'''

EDITS = [("d = lo - a;", "d = hi - a;"), ("e = hi - b;", "e = a - b;"), ("r = 1.0f / d;", "r = 1.0f / e;"), ("r = 1.0f / d;", "r = 1 / d;"), ("f32 lo", "float lo"),
         ("    f32 e;\n", ""), ("    f32 r;\n", ""), ("d = lo - a;", "d = lo - a; lo = 2.0f;"), ("block_4:", "block_5:"), ("goto block_4;", "goto block_5;"),
         ("f32 num;", "s32 num;"), ("r = 1.0f / d;", "r = 1.0f / d; &r;"), ("    f32 den;\n", "    f32 den;\n    f32 k;\n"), ("e = hi - b;", "e = hi - lo;"),
         ("d == 0.0f", "d != 0.0f"), ("mix", "other"), ("    f32 d;\n", "    f32 d = 0;\n"), ("e = hi - b;", "e = hi - b;\n    k = 1.0f / e;"),
         ("return 0.5f;", "return 0.25f;"), ("    return 0.5f;", "    while (x) { }\n    return 0.5f;")]
SIMPLE_EDITS = [("d = x1 - x0;", "d = x1 - t;"), ("r = 1.0f / d;", "r = 1.0f / t;"), ("f32 x0", "int x0"), ("return t * r;", "return t * r + d;"), ("f32 r;", "f32 r = 1;"),
                ("x1 - x0", "x0 - x1"), ("1.0f / d", "1.0F / d"), ("1.0f / d", "1.0 / d"), ("interp", "mix"), ("d == 0.0f", "x1 == 0.0f"), ("    f32 d;\n", "")]


def args(rng):
    if rng.random() < .55:
        src, edits = SOURCE, EDITS
    else:
        src, edits = SIMPLE, SIMPLE_EDITS
    for _ in range(rng.choice([0, 0, 1, 1, 2])):
        old, new = rng.choice(edits)
        src = src.replace(old, new, 1)
    name = "mix" if src is SOURCE or "mix(" in src else "interp"
    if "other(" in src:
        name = "other"
    return [src, name if rng.random() < .93 else rng.choice(["interp", "mix", "g"])]


FUNCTIONS = {"param_difference_reuse.variants": args}
