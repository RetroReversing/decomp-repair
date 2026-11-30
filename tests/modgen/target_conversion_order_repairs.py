"""Generators for target_conversion_order_repairs: one per repair function (Python's `variants` takes the repair function itself, so each repair is
run through `variants(source, name, header, [(repair, args)])`). Sources are small functions each repair's pattern fits, mutated (types, shapes, escapes,
other statements) with evidence sets that match, nearly match, or do not."""
from decomprepair import target_conversion_order_repairs as repairs

from . import common

HEADERS = ["", "", "", "", "", "int pick(int);", "extern const double bias;", "#define tmp 1", "volatile int q;", "extern s8 tab[][4];"]


def pick(rng, values, odds=.7):
    return values[0] if rng.random() < odds else rng.choice(values)


def one(fn, sources, edits, evidence):
    def args(rng):
        src = common.mutate(rng, rng.choice(sources), edits, rounds=(0, 0, 0, 1, 1, 2))
        if rng.random() < .02:
            src = src.replace("}", "", 1)
        header = rng.choice(HEADERS) if rng.random() < .35 else ""
        return [src, "f" if rng.random() < .96 else "g", header, *evidence(rng)]
    return args


# --- inequality
INEQ = [
    'int f(int word, int test) { int tmp; tmp = word ^ 0x20; if (test) { visit(word); } return tmp != 0; }',
    'int f(int word, int test) { int tmp; if (test) { visit(word); tmp = word ^ 0x20; } else { tmp = word ^ 0x20; } return tmp != 0; }',
    'int f(int word, int test) {\n    int tmp;\n    int out;\n    tmp = word ^ 0x20;\n    if (!test) { visit(word); }\n    out = tmp != 0;\n    return out;\n}',
]
INEQ_EDITS = [
    ("visit(word)", "visit(&word)"), ("visit(word)", "visit(tmp)"), ("int tmp;", "unsigned tmp;"), ("int tmp;", "float tmp;"), ("int tmp;", "int tmp, z;"), ("tmp != 0;", "tmp != 0u;"),
    ("tmp != 0;", "tmp != 1;"), ("0x20", "32"), ("0x20", "0x21"), ("0x20", "0x"), ("(int word", "(unsigned word"), ("test", "tmp"), ("test", "word"), ("word ^", "tmp ^"), ("{ int tmp;", "{ int tmp; int w2 = word;"),
    ("return tmp", "tmp = 3; return tmp"), ("return tmp != 0;", "if (word) { return 1; } return tmp != 0;"), ("{ int tmp;", "{ int tmp; { int q; }"), ("tmp = word", "tmp  =  word"), (" if (test)", " if ( !test )"),
    ("visit(", "other("), ("int test", "int *test"), ("int tmp;", "int tmp; int *tmp2 = &tmp;"), ("return tmp != 0;", "return tmp != 0 && word;"),
]


def ineq_evidence(rng):
    return [{("visit", 32)} if rng.random() < .7 else rng.choice([{("visit", 31)}, {("other", 32)}, {("visit", 32), ("other", 7)}, set()])]


# --- argument_carriers
CARRY = [
    'int f(int first, int second, float x, float y) { int a, b; a = (int)x; b = (int)y; return (a << 8) | b; }',
    'int f(int first, int second, int third, float x, float y, float z) { int a; int b; int c; a = (int)x; b = (int)y; c = (int)z; return (a << 16) | (b << 8) | c; }',
    'int f(int first, int second, float x, float y) {\n    int a;\n    a = (int)x;\n    int b = (int)y;\n    return ((a << 8) | b);\n}',
]
CARRY_EDITS = [
    ("| b", "| b | first"), ("int first", "unsigned first"), ("int first", "float first"), ("float x", "double x"), ("float y", "int y"), ("(int)x", "(unsigned)x"), ("(int)y", "(int)x"), ("int a, b;", "int a, b; a = 0;"),
    ("<< 8", "<< 8 | f2(a)"), ("return", "return 0; return"), ("a << 8", "a * 8"), ("| b;", "| b ^ first;"), ("int a, b;", "unsigned a, b;"), ("a = (int)x;", "a = (int)x; b = (int)x;"),
    ("int a; int b; int c;", "int a; int b; int c; c = 1;"), ("int first, int second,", "int first, int second, int pad,"), ("float x", "float first2"), ("{ int", "{ char first_; int"),
]


def carry_evidence(rng):
    return [rng.choice([(0, 1)] * 5 + [(1, 0), (0,), (0, 1, 2), (1, 2), (2,), (5,), (0, 9), ()])]


# --- float_products
PRODUCT = [
    'float f(float a,float b,float shared) { float x,y; x=-a*shared; y=b*shared; return x-y; }',
    'double f(double a, double b, double shared) {\n    double x;\n    double y;\n    x = a * shared;\n    y = b * shared;\n    return x - y;\n}',
    'float f(float a,float b,float c) { float x; float y; float z; x=a*b; y=c*b; z=x+y; return z; }',
]
PRODUCT_EDITS = [
    ("y=b*shared", "y=x*shared"), ("x=-a*shared", "if (a) x=-a*shared"), ("float x,y;", "int x,y;"), ("float a", "int a"), ("shared; y", "shared;\n y"), ("b*shared", "b*a"), ("x=-a", "x=a"),
    ("float x,y;", "float x,y; float *p = &x;"), ("return", "x = 1; return"), ("a * shared", "a * b"), ("y = b * shared", "y = b * a"), ("x=a*b; y=c*b", "x=a*b; y=c*b2"), ("float x;", "double x;"),
    ("-a", "- a"), ("x=-a*shared;", "x=-a*shared; foo();"),
]


def product_evidence(rng):
    return ["s" if rng.random() < .6 else "d"]


# --- modulo_selector
MOD = [
    'int pick(int);\nint f(int x) { int v; v = pick(x) % 3; switch (v) { case 0: return 1; default: return 2; } }',
    'unsigned pick(int);\nint f(int x) { unsigned int v; v = pick(x) % 4u; switch (v) { case 0: return 1; default: return 2; } }',
    's32 pick(s32);\nint f(int x) {\n    s32 v;\n    v = pick(x) % 3;\n    switch (v) {\n    case 1: return 5;\n    }\n    return 0;\n}',
]
MOD_EDITS = [
    ("pick(int)", "pick(float)"), ("int pick(int);\n", ""), ("unsigned pick(int);\n", "int pick(int);\n"), ("s32 pick(s32);", "u32 pick(s32);"),
    ("% 3", "% 5"), ("% 3", "% 3L"), ("% 4u", "% 4"), ("% 3", "% 3u"), ("int v;", "unsigned v;"), ("int v;", "float v;"), ("pick(x)", "pick(v)"), ("return 0;", "return v;"), ("switch (v)", "switch (x)"),
    ("v = pick", "v=pick"), ("int f(int x)", "int pick(int);\nint f(int x)"), ("int f(int x)", "unsigned pick(int);\nint f(int x)"), ("int f(int x)", "long pick(int);\nint f(int x)"),
    ("int f(int x)", "unsigned pick(int); int pick(int);\nint f(int x)"), ("int f(int x)", "int pick(unsigned);\nint f(int x)"), ("int v;", "int v; int *p = &v;"), ("% 3", "% 0x3"),
]


def mod_evidence(rng):
    return [rng.choice([{3}] * 4 + [{4}, {3, 4}, {5}, set()])]


# --- ido_store
IDO = [
    'struct S { int a; int b; };\nvoid f(struct S *p, int x) { p->a = 5; p->b = x; call(x); }',
    'struct S { int a; int b; };\nvoid f(struct S *p, int x) {\n    p->a = 0x10;\n    p->b = x;\n    call(x);\n}',
    'struct S { s32 a; u32 b; float c; };\nvoid f(struct S *p, int x) { p->a = 1; p->b = x; call(x); }',
]
IDO_EDITS = [
    ("call", "other"), ("p->b = x", "p->a = x"), ("p->a = 5", "p->c = 5"), ("struct S *p", "struct T *p"), ("int a;", "char a;"), ("int b;", "int b : 3;"), ("int x", "float x"), ("call(x)", "call(p)"), ("call(x)", "call(S)"),
    ("p->a = 5;", "p->a = 5.0;"), ("p->a = 5;", "p->a = y;"), ("struct S {", "union U { int z; }; struct S {"), ("{ p->a", "{ int S = 1; p->a"), ("int a; int b;", "int a; int b; int a2;"),
    ("void f", "#define call(x) x\nvoid f"), ("p->b = x;", "p->b = x; p->a = 6;"), ("struct S *p", "struct S * p"), ("int a;", "volatile int a;"),
]


def ido_evidence(rng):
    return [rng.choice([{"call"}] * 5 + [{"other"}, {"call", "other"}, set()])]


# --- reciprocal
RECIP = [
    'float f(float scale, int n) { int i; float s; s = 0.0f; for (i = 0; i < 4; i++) { s += (1.0f / scale); } return s; }',
    'float f(float scale, float other) {\n    int i;\n    float s;\n    s = 0.0f;\n    for (i = 0; i < 16; ++i) {\n        s += other * (1.0f / scale);\n        s += (1.0F / scale);\n    }\n    return s;\n}',
    'float f(float scale, int n) { int i; float s; s = 0.0f; while (n) { s += (1.0f / scale); n--; } return s; }',
]
RECIP_EDITS = [
    ("i < 4", "i < n"), ("i < 4", "i < 0"), ("i < 4", "i <= 4"), ("i++", "i += 2"), ("i = 0", "i = 1"), ("float scale", "double scale"), ("float scale", "int scale"), ("(1.0f / scale)", "(2.0f / scale)"),
    ("return s;", "return s + scale;"), ("s = 0.0f;", "s = scale;"), ("s += (1.0f", "s += scale + (1.0f"), ("s = 0.0f;", "s = 0.0f; scale = 2.0f;"), ("int i;", "int i; int j;"), ("{ s +=", "{ { s +="),
    ("float s;", "float s; float *q = &scale;"), ("float s;", "float s; scale;"), ("for (i", "for ( i"), ("return s;", "for (i = 0; i < 2; i++) { s += scale; } return s;"), ("i++", "++i"),
]


def recip_evidence(rng):
    return []


# --- early_index
EARLY = [
    'float f(unsigned int a, unsigned int b, float *t) { float r; int idx; r = (float)a; idx = b >> 8; return r + t[idx]; }',
    'float f(unsigned int a, unsigned int b, float *t) {\n    float r;\n    s32 idx;\n    r = (f32)(a & 0xFF);\n    idx = b >> 16;\n    return r + t[idx];\n}',
    'float f(unsigned int a, unsigned int b, float *t) { float r; int idx; r = (float)(a); idx = b >> 8; return t[ idx ] + r; }',
]
EARLY_EDITS = [
    (">> 8", ">> 16"), (">> 8", ">> 9"), ("unsigned int a", "int a"), ("unsigned int b", "int b"), ("unsigned int b", "unsigned int a2, unsigned int b"), ("float r;", "int r;"), ("int idx;", "unsigned idx;"),
    ("int idx;", "float idx;"), ("t[idx]", "t[0]"), ("(float)a", "(float)idx"), ("(float)a", "(float)(a + 1)"), ("(float)a", "(float)b"), ("idx = b", "idx = a"), ("r = (float)a;", "r = (float)a; idx = 0;"),
    ("a & 0xFF", "a & 255"), ("a & 0xFF", "a & b"), ("(a & 0xFF)", "(a | 0xFF)"), ("return r", "r = 1; return r"), ("{ float r;", "{ float r; float *q = &idx;"), ("(float)a;", "(float) a ;"), ("(f32)", "(double)"),
]


def early_evidence(rng):
    return [rng.choice([{8}] * 4 + [{16}, {8, 16}, {9}, set()])]


# --- table_offset
TABLE = [
    'int f(int row, int col) { return tab[row][col] + tab[row][2]; }',
    'int f(int row, int col) {\n    int a;\n    a = tab[row][col];\n    return a + tab[row][1];\n}',
    'int f(int row, int col) { return tab[row][col]; }',
    'int f(int row, int col) { int a = tab[row][col]; { return a + tab[col][row]; } }',
]
TABLE_EDITS = [
    ("tab[row]", "tab[col]"), ("[col]", "[row + 1]"), ("[2]", "[col]"), ("tab[row][1]", "tab[row][0x1]"), ("int row", "float row"), ("int row", "unsigned int row"), ("int col", "char col"),
    ("return", "tab[row][col] = 1; return"), ("return", "tab[row][col]++; return"), ("return", "p = &tab[row][col]; return"), ("return", "sizeof(tab[row][col]); return"), ("return", "x = sizeof tab[row][col]; return"),
    ("int a;", "int a; int tab;"), ("row", "row_"), ("+ tab", "+ 2 * tab"), ("tab[row][col]", "tab[row][col] += 1"), ("return a", "tab; return a"),
]
TABLE_HEADERS = ["extern s8 tab[][4];", "extern s8 tab[][4];", "extern s8 tab[3][4];", "extern signed char tab[][4];", "extern s8 tab[][1];", "extern s8 tab[][70000];", "extern s8 tab[][4]; extern s8 tab[][8];", "extern u8 tab[][4];", ""]


def table_args(rng):
    src = common.mutate(rng, rng.choice(TABLE), TABLE_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    syms = rng.choice([{"tab"}] * 5 + [{"other"}, {"tab", "other"}, set()])
    return [src, "f", rng.choice(TABLE_HEADERS), syms]


# --- signed_bound
BOUND = [
    'int f(unsigned long long a, unsigned long long b, long long limit) { if ((a - b) < limit) { return 1; } return 0; }',
    'int f(unsigned long long a, long long b, long long limit) {\n    int r;\n    r = (a - b) > limit;\n    return r;\n}',
    'int f(u64 a, s64 b, s64 limit) { return (b - a) <= limit; }',
    'int f(unsigned long long a, unsigned long long b, long long limit) { if (a - b < limit) { return 1; } return 0; }',
]
BOUND_EDITS = [
    ("long long limit", "unsigned long long limit"), ("long long limit", "int limit"), ("unsigned long long a", "long long a"), ("unsigned long long b", "long long b"), ("(a - b)", "(a - b - 1)"),
    ("(a - b)", "((a - b)"), ("(a - b) <", "(a - b) <="), ("< limit", "< limit && a"), ("< limit", "< limit || b"), ("if (", "while ("), ("int f(", "int g(int); int f("), ("return 0;", "limit = 1; return 0;"),
    ("a - b", "a - c"), ("limit)", "a)"), ("{ if", "{ long long limit2; if"), ("limit)", "limit )"), ("return 1;", "return limit;"), ("(b - a) <= limit", "(b - a) <= limit + 1"),
]


def bound_evidence(rng):
    return []


# --- named_bias
BIAS = [
    'double f(unsigned int w) { double d; d = (double)w; return d; }',
    'double f(unsigned int w, unsigned int v) {\n    double d;\n    double e;\n    d = (double)w;\n    e = (double)v;\n    return d + e;\n}',
    'f64 f(u32 w) { f64 d; d = (f64)w; return d; }',
    'double f(unsigned int w, unsigned int v, unsigned int u, unsigned int t, unsigned int s) { double a, b, c, d, e; a = (double)w; b = (double)v; c = (double)u; d = (double)t; e = (double)s; return a + b + c + d + e; }',
]
BIAS_EDITS = [
    ("unsigned int w", "int w"), ("double d;", "float d;"), ("double d;", "double d; double *q = &d;"), ("(double)w", "(double)(w)"), ("(double)w", "(float)w"), ("return d", "return bias + d"), ("d = ", "d  =  "),
    ("double d;", "double d; int repair_signed_word;"), ("unsigned int w", "unsigned w"), ("double d;", "double d; d = 1.0;"), ("{ double d;", "{ if (w) { double d; } double d;"), ("(double)v", "(double)w"),
    ("d = (double)w;", "d = (double)w; w = 1;"), ("w) {", "w) { double bias2;"), ("e = (double)v;", "e = (double)v; e = (double)v;"),
]
BIAS_HEADERS = ["extern const double bias;", "extern const double bias;", "extern const f64 bias;", "extern double bias;", "const double bias;", "extern const double bias; int repair_signed_word;", ""]


def bias_args(rng):
    src = common.mutate(rng, rng.choice(BIAS), BIAS_EDITS, rounds=(0, 0, 0, 1, 1, 2))
    syms = rng.choice([{"bias"}] * 5 + [{"other"}, {"bias", "other"}, set()])
    return [src, "f", rng.choice(BIAS_HEADERS), syms]


def named(fn, args, wrap):
    return (f"target_conversion_order_repairs.{fn}", args, wrap)


_CASES = [
    named("inequality", one("inequality", INEQ, INEQ_EDITS, ineq_evidence), lambda s, n, h, w: repairs.variants(s, n, h, [(repairs.inequality, (w,))])),
    named("argument_carriers", one("argument_carriers", CARRY, CARRY_EDITS, carry_evidence), lambda s, n, h, p: repairs.variants(s, n, h, [(repairs.argument_carriers, (p,))])),
    named("float_products", one("float_products", PRODUCT, PRODUCT_EDITS, product_evidence), lambda s, n, h, p: repairs.variants(s, n, h, [(repairs.float_products, (p,))])),
    named("modulo_selector", one("modulo_selector", MOD, MOD_EDITS, mod_evidence), lambda s, n, h, d: repairs.variants(s, n, h, [(repairs.modulo_selector, (d,))])),
    named("ido_store", one("ido_store", IDO, IDO_EDITS, ido_evidence), lambda s, n, h, c: repairs.variants(s, n, h, [(repairs.ido_store, (c,))])),
    named("reciprocal", one("reciprocal", RECIP, RECIP_EDITS, recip_evidence), lambda s, n, h: repairs.variants(s, n, h, [(repairs.reciprocal, ())])),
    named("early_index", one("early_index", EARLY, EARLY_EDITS, early_evidence), lambda s, n, h, c: repairs.variants(s, n, h, [(repairs.early_index, (c,))])),
    named("table_offset", table_args, lambda s, n, h, y: repairs.variants(s, n, h, [(repairs.table_offset, (y,))])),
    named("signed_bound", one("signed_bound", BOUND, BOUND_EDITS, bound_evidence), lambda s, n, h: repairs.variants(s, n, h, [(repairs.signed_bound, ())])),
    named("named_bias", bias_args, lambda s, n, h, y: repairs.variants(s, n, h, [(repairs.named_bias, (y,))])),
]
FUNCTIONS = {name: args for name, args, _ in _CASES}
WRAPPERS = {name: wrap for name, _, wrap in _CASES}
