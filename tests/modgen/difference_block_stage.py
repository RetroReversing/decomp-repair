"""Generators for difference_block_stage (tests/module_diff.py): statements holding `(X - K) - Y` and `X - (Y - K)`."""
from modgen.common import c_text

FIELDS = ["M2C_FIELD(&D_800AD200, s32 *, -0x1C)", "M2C_FIELD(arg0, u32 *, 4)", "M2C_FIELD(p, s16 *, 0)", "M2C_FIELD(p, M2C_UNK32 *, 8)",
          "*(s32 *)(p + 4)", "*(u32 *)p", "a", "b", "n", "(a)", "g(a)", "a < 3", "a * 2", "q", "M2C_FIELD(x, s32 *, y)"]
CONSTS = ["0x11310", "8", "1", "0x10U", "3L", "0", "x"]
OTHERS = ["M2C_FIELD(&D_800AD200, s32 *, 0)", "b", "p[1]", "c"]


def diff(rng):
    e, k, y = rng.choice(FIELDS), rng.choice(CONSTS), rng.choice(OTHERS)
    s1, s2 = rng.choice(["-", "-", "+"]), rng.choice(["-", "-", "+", "*"])
    return rng.choice([f"({e} {s1} {k}) {s2} {y}", f"({e} {s1} {k}) - {y}", f"{y} - ({e} {s1} {k})", f"{y} - ({e} - {k})", f"-({e} - {k})",
                       f"(({e} - {k}) - {y}) >> 3", f"(s32) ({y} - ({e} - {k}))"])


def stmt(rng):
    d = diff(rng)
    return rng.choice([f"*out = {d};", f"D_800AA590 = (s32) ({d}) >> 3;", f"return {d};", f"if ({d}) {{ x = 1; }}", f"while ({d}) {{ x--; }}",
                       f"lab: x = {d};", f"x = {d} + ({d});", f"goto {d};", f"out[0] = {d};", f"do {{ n = p[1]; }} while (0);", "x = 1;",
                       f"{{ x = {d}; }}", f"x = ({FIELDS[1]} - 5) - ({FIELDS[2]} - 6);"])


def args(rng):
    pre = "".join(f"    {rng.choice(['s32 span;', 'do { n = p[1]; } while (0);', 'do { if (n) { break; } } while (0);', 'do { n = 2; } while (1);', 's32 span2;'])}\n"
                  for _ in range(rng.randint(0, 2)))
    body = "".join(f"    {stmt(rng)}\n" for _ in range(rng.randint(1, 3)))
    if rng.random() < .3:
        body += "    {\n        " + stmt(rng) + "\n    }\n"
    params = rng.choice(["u32 a, s32 b, s32 *out", "s32 a, u32 b, u32 *out, u32 *p", "void *arg0, u32 a, s32 b, s32 *out, s32 *p, s16 n", "u32 a, u32 b, u32 *p, u32 *out, int n, unsigned c"])
    decl = rng.choice(["", "    u32 n;\n", "    unsigned x;\n", "    int q;\n"])
    src = f"void f({params}) {{\n{decl}{pre}{body}}}\n"
    if rng.random() < .08:
        src = src.replace("}\n", "", 1) if rng.random() < .5 else "#define M2C_FIELD(e, t, o) 0\n" + src
    return [src, rng.choice(["f"] * 19 + ["h"])]


def blank_args(rng):
    return [c_text(rng, 10) + rng.choice(["(a) [b (c)] ", "", "((x))"])]


def sub_args(rng):
    return [rng.choice(["a - ", "a -- ", "return - ", "x[1] -", "(b) - ", "- ", "", "a->", "f(x) -  ", c_text(rng, 4) + " -"])]


FUNCTIONS = {"difference_block_stage.variants": args, "difference_block_stage._blanked": blank_args, "difference_block_stage._is_subtrahend": sub_args}
