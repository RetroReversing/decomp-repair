"""Generators for field_scalar_stage (tests/module_diff.py)."""

HEAD = ["typedef struct { f32 x, y, z; } Vec3;\n", "typedef struct { float u; float v; } UV;\n", "typedef struct { f32 x, y, z; } Vec3;\ntypedef struct S { f32 a; f32 b; } Pair;\n",
        "typedef struct { f32 x, x; } Dup;\n", "typedef struct { s32 n; f32 x; } Bad;\n"]
LINES = ["    e.x = a->x - c->x;", "    e.y = a->y - c->y;", "    e.z = a->z - c->z;", "    p.x = d->y * e.z - d->z * e.y;",
         "    p.y = d->z * e.x - d->x * e.z;", "    p.z = d->x * e.y - d->y * e.x;", "    det = e.x * p.x + e.y * p.y + e.z * p.z;",
         "    *out = d->x * det;", "    if (det < 1e-10f) return 0;", "    foo(&e);", "    e.x = 2.0f;", "    a->x = 1.0f;", "    q[1] = det;",
         "    while (det) { det = 0; }"]


def variants(rng):
    head = rng.choice(HEAD[:3] + HEAD[:2]) if rng.random() < .9 else rng.choice(HEAD)
    t = "Vec3" if "Vec3" in head else ("UV" if "UV" in head else "Dup")
    params = rng.choice([f"{t} *a, {t} *d, {t} *c, f32 *out", f"const {t} *a, {t} *d", f"{t} *a, f32 *out", "s32 n"])
    decls = rng.choice(["    Vec3 e, p;\n    f32 det;\n", f"    {t} e;\n    {t} p;\n    f32 det;\n", "    Vec3 e;\n", "", "    f32 det;\n\n"])
    body = [l for l in LINES[:8] if rng.random() < .9]
    if rng.random() < .5:
        body = LINES[:8]
    for _ in range(rng.choice([0, 0, 1, 2])):
        body.insert(rng.randint(0, len(body)), rng.choice(LINES[8:]))
    src = head + f"s32 cross({params})\n{{\n" + decls + "\n".join(body) + "\n    return 1;\n}\n"
    if rng.random() < .1:
        return [src, "nothere"]
    return [src, "cross"]


FUNCTIONS = {"field_scalar_stage.variants": variants}
