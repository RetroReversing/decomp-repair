"""Generators for copied_field_compound (tests/module_diff.py): a local loaded from a field, other stores between, and the field stored back
as `t op x` (offset-cast, M2C_FIELD and member spellings), with optional `do { } while (0)` fences, calls and control flow."""


def spell(rng, style, base, k, ty):
    return {0: f"*(({ty} *) (((char *) {base}) + {k}))", 1: f"*({ty} *)((u8 *){base} + {k})", 2: f"M2C_FIELD({base}, {ty} *, {k})"}[style]


def args(rng):
    base = rng.choice(["arg0", "p"])
    ty = rng.choice(["s32"] * 5 + ["u32", "s16", "f32", "int"])
    style = rng.choice([0, 0, 1, 2, 3])
    member = style == 3

    def field(k, m):
        return f"{base}->{m}" if member else spell(rng, style, base, k, ty)

    y, speed, prev = field("0x1C", "y"), field("0x3C", "speed"), field("0x44", "prev")
    if not member and rng.random() < .15:
        speed = spell(rng, rng.choice([0, 1, 2]), base, "0x1E", rng.choice(["s16", "s32"]))
    t = rng.choice(["t", "temp_v1"])
    op = rng.choice(["+", "+", "-", "*", "&", "|", "^", "/", "<<"])
    expr = rng.choice([f"{t} {op} {speed}"] * 4 + [f"{speed} {op} {t}", f"(s32) ({t} {op} ({speed}))", f"{t} {op} 5", f"{t} {op} {t}", f"{t} {op} g({speed})"])
    between = [rng.choice([f"{speed} += 0x7A;"] * 3 + [f"{prev} = {t};", f"x = {speed};", f"x = 3;", "x++;", "do { h(1); } while (0);", "g(arg0);", f"{t} = 3;",
                           f"{y} = 0;", "if (x) { x = 1; }", f"{prev} = {speed};", f"{base}->other = 1;", "x = x + 1;"]) for _ in range(rng.choice([0, 1, 1, 2, 3]))]
    load = f"{t} = {y};" if rng.random() < .9 else rng.choice([f"{t} = (s32) {y};", f"{t} = {speed};", f"{t} += {y};"])
    store = f"{y} = {expr};" if rng.random() < .9 else rng.choice([f"{y} += {expr};", f"{prev} = {expr};"])
    body = "\n  ".join([load] + between)
    if rng.random() < .5:
        body = f"do {{\n  {body}\n }} while (0);"
    src = f"void f(void *arg0, P *p)\n{{\n  s32 {t};\n  s32 x;\n  g(arg0);\n  {body}\n  {store}\n  x = 1;\n}}\n"
    if rng.random() < .04:
        src = src.replace("  s32 x;", "  volatile s32 x;")
    if rng.random() < .04:
        src = src.replace("  g(arg0);", "  #define Q 1")
    header = rng.choice(["", "", "", "union U { int a; };\n"])
    return [src, "f" if rng.random() < .97 else "g", header]


FUNCTIONS = {"copied_field_compound.variants": args}
