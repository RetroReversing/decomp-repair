"""Generators for operand_lifetime_repairs (tests/module_diff.py): two float locals assigned just before a call that takes both
(`float_argument_order`), `q = x / d; ... q * q` (`divide_square`) and `off = i * 4; *(T *)(p + off) = v;` runs (`final_offset`)."""

FLOATS = ["float", "f32", "double", "f64"]


def _header(rng):
    return rng.choice(["", "", "void f(float p, float q);", "void f(f32 a, f32 b);", "void f(float, float);", "void f(double p, double q);",
                       "void f(float a, float b);\nvoid f(float a, float b);", "void f(int a, float b);", "#define K 3\n", "#include <x.h>\n"])


def order_args(rng):
    ty = rng.choice(FLOATS[:2] * 3 + FLOATS[2:])
    decls = "".join(f"    {rng.choice([ty, ty, rng.choice(FLOATS)])} {v};\n" for v in ("x", "y", "z") if rng.random() < .9)
    rhs = lambda: rng.choice(["u * v", "u + 1.0f", "v / u", "u", "g(u)", "w->a", "u++", "v * 2.0f", "x"])
    lines = []
    for _ in range(rng.randint(1, 4)):
        lines.append(rng.choice([f"x = {rhs()};", f"y = {rhs()};", f"z = {rhs()};", "x = u * v; y = u + v;", "y = v - u;\n    x = u * v;", "h(1);",
                                 "f(x, y);", "f(u * v, u + v);", "f(x, y);", "f(y, x);", "f(u + v, v);", "f(x * 2, y - 1);", "f(x, g(y));", "if (u) { f(x, y); }",
                                 "{ x = u * v; y = u - v; f(x, y); }", "f(u - 1.0f, v * 2.0f);", "f(u / v, v + u);"]))
    src = _header(rng) + f"\nvoid func(float u, float v, struct S *w) {{\n{decls}" + "\n".join("    " + l for l in lines) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("void func", "volatile int vv;\nvoid func")
    calls = rng.choice([[["f", [0, 1]]], [["f", [0, 1]]], [["f", [1, 0]]], [["g", [0, 1]], ["f", [0, 1]]], [["f", [0, 2]]], [["f", [1, 2]], ["f", [0, 1]]]])
    if rng.random() < .03:
        calls = [["f", [0]]]
    return [src, rng.choice(["func"] * 19 + ["zz"]), rng.choice(["", "", "#define M 1\n", "int q;"]), [(c, tuple(p)) for c, p in calls]]


def square_args(rng):
    ty = rng.choice(FLOATS)
    decls = "".join(f"    {ty if rng.random() < .96 else rng.choice(FLOATS)} {v};\n" for v in ("x", "q", "d", "e") if rng.random() < .98)
    den = rng.choice(["d", "e", "(d + e)", "(d - e)", "d", "(d + e)", "(d * e)", "2.0f", "q"])
    use = rng.choice(["r = q * q;", "r = q * q;", "r = q * q + 1;", "g(q * q);", "r = q * q;", "r = q * q * q;", "r = (q * q) ? 1 : 2;", "r = x * x;", "r = q * q + q;", "if (q * q) { r = 1; }"])
    pre = rng.choice(["", "", "", "x = 3.0f;", "L1:", "goto L2;", "r = 0;"])
    post = rng.choice(["", "", "", "L2:", "x = 1;", "goto L1;"])
    src = f"void func(float d) {{\n{decls}    {pre}\n    q = x / {den};\n    {use}\n    {post}\n}}\n"
    return [src, rng.choice(["func"] * 19 + ["zz"]), rng.choice(["", "#define W 1\n"]), rng.choice(["s", "d", "sd", "", "sd"])]


def offset_args(rng):
    ty = rng.choice(["int", "s32", "unsigned int", "u32", "s16"])
    decls = f"    {ty} off;\n    {ty} j;\n"
    store = lambda: rng.choice(["*(s32 *)(p + off) = a;", "*(s32 *)(p + off) = a;", "*(u8 *) (q + 4 + off) = 0;", "*(f32 *)(p + off) = g;", "*(s32 *)(p + off) = 1;", "*(s32 *)(p + off) = 2;", "*(s16 *)(p + off) = a;", "*(s32 *)(p + off) = a;"] if rng.random() < .93 else ["*(s32 *)(p + j) = 1;", "p[off] = 1;"])
    n = rng.randint(3, 6)
    stride = rng.choice(["4", "8", "4", "8", "0x10", "12", "4u"])
    pre = rng.choice(["off = 0;", "off = j;", "use(off);", "off = 0;", "off = j;", "j = 1;", "L1:\n    off = 1;"])
    tail = rng.choice(["", "", "return;", "", "use(off);", "goto L1;", "off = 2;", "L2: a = 1;"])
    src = f"void func(void *p, void *q, int a, f32 g) {{\n{decls}    {pre}\n    off = j * {stride};\n" + "".join("    " + store() + "\n" for _ in range(n)) + f"    {tail}\n}}\n"
    return [src, rng.choice(["func"] * 19 + ["zz"]), rng.choice(["", "#define W off\n", "#define V 1\n"]), rng.choice([[4], [4, 8], [8, 16], [], [12]])]


FUNCTIONS = {"operand_lifetime_repairs.float_argument_order": order_args, "operand_lifetime_repairs.divide_square": square_args,
             "operand_lifetime_repairs.final_offset": offset_args}
