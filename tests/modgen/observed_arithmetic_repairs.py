"""Generators for observed_arithmetic_repairs (tests/module_diff.py): squared sums, the double to u32 conversion, split divisions and the in-place min/max."""

SQUARE = 'float f(void) { float x; float y; x = a; y = b; g(x*x + y*y); return 0; }'
SQ_EDITS = [("return 0;", "return x;"), ("g(x*x + y*y);", "return x*x + y*y;"), ("g(x*x + y*y);", "g(x*x + y*y + z*z);"), ("float y;", "double y;"), ("float x;", "double x; double y;"),
            ("x*x + y*y", "x*y + y*y"), ("x*x + y*y", "x*x + x*x"), ("x*x + y*y", "(x*x) + y*y"), ("g(", "&x; g("), ("float f", "int f"), ("y = b;", "y = b; z = &y;"),
            ("x*x + y*y", "x * x+y * y"), ("float x;", "f32 x;"), ("float y;", "f32 y;"), ("return 0;", "return y;"), ("x = a;", "{ x = a; }"), ("float x;", "float x; float z;")]
DOUBLE = ('void f(void) { double d; if (d >= 2147483648.0) { out = (s32)(d - 2147483648.0) | 0x80000000; } '
          'else { out = (s32) d; } }')
DB_EDITS = [("2147483648.0)", "2147483648)"), ("2147483648.0", "2.147483648e9"), ("2147483648.0)", "21474836480e-1)"), ("d >= ", "d < "), ("double d;", "float d;"),
            ("double d;", "f64 d;"), ("out = (s32) d;", "out = (int) d;"), ("out = (s32) d;", "out = d;"), ("0x80000000", "0x80000000U"), ("0x80000000", "0x8000000"),
            ("(s32)(d - 2147483648.0)", "((s32)(d - 2147483648.0))"), ("out =", "o->v ="), ("else { out", "else { o2 "), ("2147483648.0)", "2147483647.0)"),
            ("d >= 2147483648.0) { out", "d >= 2147483648.0) { out"), ("{ out = (s32)", "{ out = (int)"), ("void f", "int f"), ("d - 2147483648.0", "d - 2147483648.0e0")]
DIV = 'int f(void) { u32 n; u32 q; n = a; q = n / 192000; return q; }'
DIV_EDITS = [("u32 n;", "int n;"), ("192000", "196"), ("192000", "0x2EE00"), ("n / 192000", "n * 3 / 192000"), ("n / 192000", "n * k / 192000"), ("q = n", "q == n"),
             ("int f(void)", "int f(u32 n)"), ("u32 n;", "unsigned n;"), ("u32 n;", "unsigned int n;"), ("n = a;", "n = a; r = 1;"), ("{ u32", "{ x: u32"), ("int f", "void f")]
DIVISORS = [(1000, 192), (1000, 196), (192, 1000), (2, 96000), (4, 48000), (-1, 192000), (0, 5)]
MINMAX = ('int f(void) { int a; int b; int x; int y; x = p; y = q; a = x-u; b = y-v; '
          'out = (a < b) ? a : b; return 0; }')
MM_EDITS = [("return 0;", "return x;"), ("(a < b)", "(a > b)"), ("? a : b", "? b : a"), ("? a : b", "? a : a"), ("int y;", "u32 y;"), ("int a;", "int a, c;"),
            ("a = x-u;", "a = x-x;"), ("b = y-v;", "b = x-v;"), ("out = (a < b)", "out = a < b"), ("out = (a < b)", "out == (a < b)"), ("y = q; ", "y = q; "),
            ("int x;", "int x; int u;"), ("a = x-u;", "a = x-out;"), ("int b;", "int *b;"), ("x = p;", "x = p; z = &a;"), ("int f", "void f"), ("; a = x-u;", "; a = x - u ;")]
MM_PRE = ["", "", "", ""]


def pick(rng, src, edits, rounds=(0, 0, 1, 1, 2)):
    for _ in range(rng.choice(rounds)):
        old, new = rng.choice(edits)
        src = src.replace(old, new, 1)
    return src


def nm(rng):
    return rng.choice(["f"] * 14 + ["g"])


def hd(rng):
    return rng.choice(["", "", "", "#define Z 1", "#define x 1", "volatile int v;"])


def sq(rng):
    return [pick(rng, SQUARE, SQ_EDITS), nm(rng), hd(rng)]


def db(rng):
    return [pick(rng, DOUBLE, DB_EDITS), nm(rng), hd(rng)]


def dv(rng):
    return [pick(rng, DIV, DIV_EDITS), nm(rng), hd(rng), [list(rng.choice(DIVISORS)) for _ in range(rng.randint(0, 3))]]


def mm(rng):
    return [pick(rng, MINMAX, MM_EDITS), nm(rng), hd(rng)]


FUNCTIONS = {"observed_arithmetic_repairs.squared_terms": sq, "observed_arithmetic_repairs.double_unsigned": db,
             "observed_arithmetic_repairs.separated_divisions": dv, "observed_arithmetic_repairs.in_place_minmax": mm}
