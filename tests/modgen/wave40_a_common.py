"""Shared pieces of the wave40-A generators: small typed C functions whose statements hold chains of `*` `+` `|` `&` `^`."""

TYPES = ["s32", "u32", "u16", "s16", "u8", "f32", "s32", "u32"]
HEADERS = ["", "typedef unsigned int uint;\n", "struct Rec { f32 speed; s32 n; };\nextern struct Rec rows[8];\n", "extern volatile u32 hw;\nextern s32 g_val;\n"]
LEAVES = ["a", "b", "c", "d", "x", "(a & 7)", "(b & 255)", "(c << 4)", "(a << 12)", "(b << 11)", "7", "0x300", "(u16)a", "p", "q", "(s16)b", "rows[id].speed",
          "rows[id].n", "g_val", "hw", "f()", "(40.0f - a) / 40.0f", "p[1]", "*q", "(x >> 2)", "id", "1.5f", "s->x"]


def operand(rng, pool=None):
    return rng.choice(pool or LEAVES)


def function(rng, stmts):
    ty = rng.choice(TYPES)
    names = ["a", "b", "c", "d", "x"]
    params = ", ".join(f"{rng.choice([ty, ty, 'u16', 's32', 'u32', 'f32'])} {n}" for n in names)
    params += rng.choice(["", ", s32 *p", ", u8 *q", ", s32 id, s32 *p, u8 *q"])
    if "id" not in params:
        params += ", s32 id"
    locs = "".join(f"  {rng.choice(['s32', 'u32'])} t{i};\n" for i in range(rng.randint(0, 2)))
    body = "\n".join("  " + s for s in stmts)
    return f"{rng.choice(['s32', 'void', 'f32'])} func({params})\n{{\n{locs}{body}\n}}\n"

FUNCTIONS = {}
