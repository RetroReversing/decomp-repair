"""Generators for union_view_store: float stores written through block-scoped unions, with shared products and barriers."""
NAME = "f"

VALUES = ["t * a", "a", "sinApprox(a)", "t * a + v.f", "a * b - c", "(a * b) * c - d", "(a * b) * e + g", "(f32) (a + b)", "b"]
UNION_TYPES = [("f32", "int"), ("f32", "u32"), ("float", "s32"), ("f32", "f32"), ("int", "f32"), ("f32", "long"),
               ("f32", "unsigned int"), ("f32", "signed int"), ("f32", "unsigned"), ("f32", "u8")]


def union(rng, i):
    ft, it = rng.choice(UNION_TYPES)
    v = f"v{i}"
    swap = rng.random() < .15
    a, b = (f"{it} i", f"{ft} f") if rng.random() < .3 else (f"{ft} f", f"{it} i")
    val = rng.choice(VALUES)
    wr = "f" if not swap else "i"
    rd = "i" if rng.random() > .1 else "f"
    cast = rng.choice([it, it, it, "int", "s32", "char"])
    base = rng.choice(["arg0", "arg0", "(arg0)", "p"])
    off = rng.choice(["", " + 4", " + 8", " + 0x10", " + 12"])
    gap = rng.choice([" ", "\n    "])
    return f"{{ union {{ {a}; {b}; }} {v};{gap}{v}.{wr} = {val}; *({cast} *)((char *){base}{off}) = {v}.{rd}; }}"


def args(rng):
    n = rng.randint(0, 4)
    lines = []
    for i in range(n):
        lines.append(union(rng, i))
    for s in rng.sample(["t = a * b;", "(*(f32 *)((char *)(arg0) + 8)) = t;", "x = (a * b) * c - d;", "y = (a * b) * c + 1.0f;",
                         "if (a) { t = 1; }", "r = g(a);"], rng.randint(0, 4)):
        lines.insert(rng.randint(0, len(lines)), s)
    body = "\n    ".join(lines)
    decls = rng.choice(["    f32 t;\n    f32 x;\n    f32 y;\n", "    f32 t;\n", ""])
    src = f"f32 sinApprox(f32);\nvoid {NAME}(void *arg0, f32 a, f32 b, f32 c, f32 d) {{\n{decls}    {body}\n}}\n"
    return [src, rng.choice([NAME] * 20 + ["zz"])]


FUNCTIONS = {"union_view_store.variants": args}
