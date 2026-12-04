"""Generators for narrow_expression_repairs.variants: a narrow (8/16-bit) local assigned a pure expression of integer scalars, then read 2-6 times
straight-line in the function's own block (`t = a + b; ... x = t; put(t);`)."""
from modgen.wave21a_common import ARCHES, expr, finish, header, pick_name

RHS_GOOD = ["a + b", "a + 1", "(a & 0xFF) + b", "a * 2", "(s16)(a + b)", "a - b", "(u8)a", "a", "a + x", "(a >> 2) & 7", "b | a", "-a", "a & b", "(a + b) * (b - 2)"]
RHS = ["a + b", "a + 1", "(a & 0xFF) + b", "a * 2", "(s16)(a + b)", "a - b", "(u8)a", "a", "a + x", "(a >> 2) & 7", "b | a", "a + t", "-a", "a + *p", "a + g_v", "M + a",
       "a++ + b", "(a + b) * (b - 2)", "a + y", "unsigned a + b", "(short *) a", "a & b"]
USES = ["r = t;", "put(t);", "b = t + 1;", "r = t * 2;", "note(t);", "x = t;", "show(t, 1);", "r += t;", "t++;", "t = 1;", "b = &t;", "if (t) { r = 1; }", "r = s.t;", "many(t, t, 1);",
        "r = t & 3;", "y = t - a;", "a = 5;", "b++;", "r = b;"]


def src(rng):
    ty = rng.choice(["s16", "u8", "s8", "u16", "short", "char", "unsigned char", "s32", "int", "s16", "u8"])
    names = ["a", "b", "r"]
    decl = f"  {ty} t;\n" + "".join(f"  {rng.choice(['s32', 's32', 'int', 'u32', 's16'])} {n};\n" for n in names)
    body = [f"t = {rng.choice(RHS_GOOD) if rng.random() < .85 else rng.choice(RHS)};"]
    for _ in range(rng.randint(2, 6)):
        body.append(rng.choice(USES[:9]) if rng.random() < .93 else rng.choice(USES))
    if rng.random() < .25:
        body.insert(rng.randint(0, len(body)), rng.choice(["a = 3;", "b = a;", "r++;"]))
    if rng.random() < .1:
        body.insert(1, "if (x) {\nr = 1;\n}")
    if rng.random() < .1:
        body.insert(0, rng.choice(["x = 2;", "r = x;", "a = b;"]))
    params = rng.choice(["s32 x, s32 y", "s32 x, s32 y", "s32 x, s16 y", "int x, s32 *p", "s32 x"])
    text = f"void h({params}) {{\n{decl}" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        text = "#define M 3\n" + text
    return finish(rng, text)


def args(rng):
    return [src(rng), pick_name(rng), header(rng, always=("put", "note", "show", "many")), rng.choice(ARCHES)]


FUNCTIONS = {"narrow_expression_repairs.variants": args}
