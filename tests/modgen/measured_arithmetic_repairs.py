"""Generators for measured_arithmetic_repairs (tests/module_diff.py): a short local loaded and masked in a halfword store,
and a float constant local written after an earlier one's last use."""


def halfword(rng):
    ty = rng.choice(["short", "s16", "signed short", "short", "short", "s16"] * 3 + ["s32", "u16"])
    mask = rng.choice(["0xffe0", "0xFFE0", "0xffe0u", "65504", "0x7fff", "0xff", "0xffe0"] * 3 + ["0x", "00", "0xffe0L"])
    load = rng.choice(["w = *(short *)p;", "w = *(s16 *)p;", "w = *(short *)p;"] * 4 + ["w = *(short*)p + 1;", "w = 3;"])
    extra = rng.choice([""] * 30 + [" save(&w);", " w++;", " w += 1;", " w = 0;", " sizeof(w);"])
    store = rng.choice(["*(short *)out = w & %s;"] * 5 + ["*(u16 *)(out + 2) = (w & %s) | 1;", "*(unsigned short *)out = w & %s;", "*(short *)out = w & %s;", "*(int *)out = w & %s;",
                        "*(short *)out = w && %s;", "*(short *)out = (w & %s) + (w & %s);", "*(short *)out == w & %s;"])
    store = store.replace("%s", mask)
    decl = rng.choice([f"{ty} w;"] * 15 + [f"{ty} w; int w2;", f"{ty} w; {ty} w;", "int q;"])
    pre = rng.choice([""] * 12 + [" {", " if (p) {"])
    post = " }" if pre else ""
    src = f"void f(short *p, short *out) {{ {decl}{pre} {load}{extra} {store}{post} }}"
    if rng.random() < .1:
        src = "#define K 1\n" + src
    masks = rng.choice([[0xffe0], [0xffe0, 0x7fff], [0xffe0], [65504], [0xffe0], [255, 65504]] * 3 + [[]])
    return [src, rng.choice(["f"] * 25 + ["g"]), rng.choice([""] * 6 + ["#define w q\n", "typedef short s16;\n"]), masks]


def floats(rng):
    ty = rng.choice(["double", "double", "float", "f32", "f64"])
    ty = ty if rng.random() < .3 else "double"
    ty2 = rng.choice([ty] * 6 + ["float", "double"])
    first = rng.choice(["1.0", "2.5f", "0.5", "1e3", ".25", "3.", "7"])
    second = rng.choice(["3.0", "4.5f", "1.5", ".75", "2e2", "8.0f", "9"])
    decl2 = rng.choice([f"{ty2} scale;"] * 8 + [f"{ty2} scale = 1.0;", "int scale;"])
    use1 = rng.choice(["if (x > earlier) return x;", "q = earlier * 2;", "q = earlier;", "q = x / earlier;"] * 4 + ["save(&earlier);", "q = 1;", "earlier = 2;"])
    write = rng.choice([f"scale = {second};"] * 8 + [f"{ty2} scale = {second};", f"scale == {second};", f"scale = x;"])
    use2 = rng.choice(["return calc(x) * scale;", "return scale / x;", "q = scale * scale;"] * 4 + ["return calc(x) * scale + earlier;", "return x;", "scale += 1; return scale * 2;", "return &scale;"])
    wrap = rng.choice([("", "")] * 14 + [("{ ", " }"), ("if (x) { ", " }")])
    first_decl = rng.choice([f"{ty} earlier = {first};"] * 6 + [f"{ty} earlier; earlier = {first};", f"{ty} earlier;"])
    mid = rng.choice([""] * 12 + [" other = 4.0;", " {", " int q;", " double other;"])
    src = f"{ty} f({ty} x) {{ {first_decl} {decl2} {wrap[0]}{use1} {mid} {write} {use2}{wrap[1]} }}"
    if rng.random() < .05:
        src = "#define K 1\n" + src
    return [src, rng.choice(["f"] * 25 + ["g"]), rng.choice([""] * 8 + ["#define scale 1\n"])]


FUNCTIONS = {"measured_arithmetic_repairs.halfword_use": halfword, "measured_arithmetic_repairs.reused_float": floats}
