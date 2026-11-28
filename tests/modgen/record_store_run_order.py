"""Generators for record_store_run_order (tests/module_diff.py): runs of independent stores into local records."""

TYPEDEFS = [
    "typedef struct {\n  f32 x;\n  f32 y;\n  f32 z;\n} Vec3f;\n",
    "typedef struct Vec3i { s16 x, y, z; } Vec3i;\n",
    "typedef struct { s32 *p; s32 a[2]; s32 b; } Pair;\n",
]
TYPES = ["Vec3f", "Vec3i", "Pair"]
MEMBERS = {"Vec3f": ["x", "y", "z"], "Vec3i": ["x", "y", "z"], "Pair": ["b", "a", "p"]}


def args(rng):
    names = ["top", "bot", "box", "tmp"]
    rng.shuffle(names)
    decls, recs = [], []
    for n in names[: rng.randint(2, 4)]:
        t = rng.choice(TYPES + ["Vec3f", "Vec3i"])
        decls.append((n, t))
    lines = []
    for n, t in decls:
        for m in MEMBERS[t]:
            if rng.random() < .9:
                idx = f"[{rng.randint(0, 1)}]" if rng.random() < .3 else ""
                rhs = rng.choice(["a->x", "0", "-115", "1.0f", "100.0f", "b + 1", "g(1)", "c = 2", "top.x" if rng.random() < .2 else "7"])
                lines.append(f"{n}{idx}.{m} = {rhs};")
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(["below = 0.0f;", "above = 0.0f;", "k = 1;"]))
    if rng.random() < .85:
        rng.shuffle(lines)
    if rng.random() < .1 and lines:
        lines.append(lines[0])
    src = "".join(TYPEDEFS) if rng.random() < .8 else ""
    header = "".join(TYPEDEFS) if not src else ""
    sep = rng.choice(["\n  ", "\n  ", "\n\n  ", " "])
    body = "  " + sep.join(lines)
    if rng.random() < .15 and len(lines) > 4:
        body = body.replace(lines[2], lines[2] + "\n  foo();", 1)
    declaration = "".join(f"  {t} {n}{'[2]' if rng.random() < .3 else ''};\n" for n, t in decls)
    if rng.random() < .1:
        declaration = declaration.replace("  Vec3f", "  Vec3f *", 1)
    src += "void handler(Vec3f *a, s32 b)\n{\n" + declaration + body + "\n}\n"
    return [src, rng.choice(["handler"] * 20 + ["nope"]), header]


FUNCTIONS = {"record_store_run_order.variants": args}
