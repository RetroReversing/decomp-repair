"""Generators for target_inline_storage_repairs: one per repair (Python's `variants` takes the repair function itself, so each runs
through `variants(source, name, header, [(repair, argument)])`). Sources are small functions each repair's pattern fits, mutated."""
import struct

from decomprepair import target_inline_storage_repairs as repairs

from . import common

HEADERS = ["", "", "", "", "struct P { f32 x; f32 y; };", "extern int work(void);", "#define h 1", "volatile int q;"]


def one(sources, edits, evidence=None, headers=HEADERS):
    def args(rng):
        src = common.mutate(rng, rng.choice(sources), edits, rounds=(0, 0, 0, 1, 1, 2))
        if rng.random() < .02:
            src = src.replace("}", "", 1)
        header = rng.choice(headers) if rng.random() < .3 else ""
        return [src, "f" if rng.random() < .96 else "g", header, *(evidence(rng) if evidence else [])]
    return args


SHARED = [
    'static inline int h(int x,int y) { if (!x) return 0; if (!y) return 0; return y; } int f(int a,int b) { return (short)h(a,b); }',
    'static inline s32 h(int x,int y) { if (x) { return 0; } if (y) return 0; if (a) return 0; return x; }\nint f(int a,int b) { return (s16)h(a,b) + (short)h(b,a); }',
    'static __inline__ int h(int x) { if (!x) return 0; if (x>3) return 0; return 5; }\nint f(int a) { return (short int)h(a); }',
]
SHARED_EDITS = [
    (" int g(", " int g("), ("return 0; return y;", "return 0; return y; "), ("return y;", "return 7;"), ("if (!y) return 0;", "if (!y) { return 0; }"), ("return y;", "if (x) return 1; return y;"),
    ("(short)h(a,b)", "h(a,b)"), ("(short)h", "(char)h"), ("static inline", "inline"), ("static inline int", "static inline unsigned"), ("int f(", "int g(int a) { return h(a,a); } int f("),
    ("if (!x) return 0;", "while (x) { x--; } if (!x) return 0;"), ("return y;", "L: return y;"), ("return 0; if", "return 0; switch (x) { } if"), ("(a,b)", "(a,b) + h(b,a)"),
]

BYTEADDR = [
    'int f(const unsigned char *p,int i) { return *(p + (i<<2)); }',
    'int f(unsigned char *p, int i) { int r; r = *(p + i * 4); return r; }',
    'int f(u8 *p, s32 i) { s32 v; v = *(p + (i * 8)); return v; }',
    'int f(char *p, int i) { return *(p+i<<3); }',
]
BYTEADDR_EDITS = [
    ("unsigned char", "unsigned short"), ("unsigned char", "char"), ("const ", ""), ("int i", "float i"), ("int i", "unsigned i"), ("<<2", "<<x"), ("(i<<2)", "(i<<2"), ("return *(p", "return *(q"),
    ("{ return", "{ i = 1; return"), ("*(p +", "*(p -"), ("int i)", "int i, u8 *p2)"), ("{ int r;", "{ int r; int *z = &i;"), ("i * 4", "i * 0x4"), ("u8 *p", "u8 *p, u8 *p"), ("return *(p", "x = (int)&p; return *(p"),
]

DEADFLOAT = [
    'void work(void); float f(float u,float v) { float early,late; early=u*v; consume(early); late=u-v; work(); return late; }',
    'float f(float u, float v) {\n    float early;\n    float late;\n    early = u * v;\n    consume(early);\n    late = u - v;\n    work();\n    return late;\n}',
    'float f(float u, float v) { float a; float b; a = u; b = v; use(a); b = u + v; work(); return b; }',
    'f32 f(f32 u, f32 v) { f32 x, y; x = u*v; y = u+v; work(); return y + 0; }',
]
DEADFLOAT_EDITS = [
    ("return late;", "return late+early;"), ("consume(early);", "if (u) { consume(early); }"), ("late=u-v; work();", "late=u-v; x = work();"), ("float early", "int early"), ("float late", "double late"),
    ("work();", "other();"), ("early=u*v;", "early=u*v; early=2;"), ("consume(early);", "consume(&early);"), ("float early,late;", "float early; float late;"), ("work(); return", "work(); early; return"),
    ("consume(early);", "consume(early); label:"), ("late=u-v;", "late=late*v;"), ("u*v", "late"), ("float a;", "float a = 1;"), ("return b;", "return b + a;"),
]
CALLEES = [{"work"}, {"work"}, {"work"}, {"other"}, {"work", "other"}, set()]

UBYTE = [
    'int f(unsigned char count, int n) { int i; i = 0; if (!count) return; while (i < count) { i++; } return i; }',
    'int f(u8 count) { s32 i; i = 0; if (count == 0) { return 3; } for (; i < count; i++) { } return i; }',
    'int f(unsigned char n) { int i; i = 0; if (n == 0) return 0; do { i++; } while (i < n); return i; }',
]
UBYTE_EDITS = [
    ("unsigned char", "char"), ("unsigned char", "unsigned short"), ("int i", "unsigned i"), ("i = 0;", "i = 1;"), ("!count", "count"), ("!count", "count == 1"), ("i++", "i--"), ("while (i < count)", "while (1)"),
    ("int n)", "int *n)"), ("count, int n", "count"), ("i < count", "i < n"), ("count)", "count, u8 count2)"), ("int i;", "int i; int *z = &count;"), ("return i;", "return count;"), ("if (!count) return;", "if (!count) return; if (!count) return;"),
    ("{ int i;", "{ int count2; int i;"), ("i = 0;", "i = i;"),
]

COORD = [
    'void f(struct P *a, struct P *b) { f32 dx; f32 dy; f32 dz; dx = a->x - b->x; dy = a->y - b->y; dz = a->x - b->y; }',
    'void f(struct P *a, struct P *b) {\n    float p;\n    float q;\n    float r;\n    p = a->x - b->y;\n    q = a->x - b->y;\n    r = a->x - b->y;\n}',
]
COORD_EDITS = [
    ("f32 dz", "int dz"), ("dz =", "q ="), ("struct P *b", "struct Q *b"), ("struct P *a", "struct P a"), ("; dy", "; foo(); dy"), ("a->y - b->y", "a->x - b->y"), ("float p", "double p"), ("p =", "q ="),
    ("dx = a->x", "dx = c->x"), ("b->x;", "b->x; "), ("f32 dx;", "f32 dx; f32 dx;"), ("a->x - b->y;", "a->x + b->y;"), ("float r;", "float r, s;"),
]
COORD_HEADERS = ["struct P { f32 x; f32 y; };", "struct P { f32 x; f32 y; };", "struct P { float x; float y; };", "struct P { f32 x, y; };", "struct P { f32 x; };", "struct P { s32 x; f32 y; };", "struct P { f32 x; f32 y; }; struct P { f32 x; f32 y; };", ""]

VOLATILE = [
    'extern struct S *gp;\nint f(void) { int a; a = *(struct S * volatile *)&gp; a += (*(struct S * volatile *)&gp)->v; return a; }',
    'extern struct S *gp;\nint f(void) { struct S *p; p = *(struct S * volatile *)&gp; return (*(struct S * volatile *)&gp)->v + p->v; }',
    'extern T *gp;\nint f(void) { return (*(T * volatile *)&gp)->a + (*(T * volatile *)&gp)->b; }',
]
VOLATILE_EDITS = [
    ("extern struct S *gp;", "extern struct S *gp; extern struct S *gp;"), ("(struct S * volatile *)&gp", "(struct S * volatile *)&gq"), ("a = *(struct", "gp = 0; a = *(struct"), ("a +=", "gp ="), ("&gp)->v", "&gp)->v; gp++"),
    ("struct S * volatile", "struct T * volatile"), ("extern", "static"), ("return a;", "return gp ? a : 0;"), ("int a;", "int a; int *z = &gp;"), ("&gp", "&gp, gp"), ("f(void)", "f(struct S *gp)"), ("volatile", "const"),
    ("extern T *gp;", "extern T * gp;"), ("*gp", "*  gp"), (" return", " gp == 0; return"),
]
VOL_HEADERS = ["", "", "extern int gp;", "#define gp x", "struct S { int v; };"]

NARROW = [
    'void f(int c, int v) { int t; int u; if (c) { t = (u8)v; a(t); b(t); } else { t = (u8)v; a(t); b(t); } }',
    'void f(int c, int v) { int t; int u; if (c > 1) { t = (unsigned char)v; a(t, 1); b(2, t); } else { t = (unsigned char)v; a(t, 1); b(2, t); } }',
    'void f(int c, int v) { int t; if (c) { t = (u16)v; a(t); b(t); } else { t = (u16)v; a(t); b(t); } }',
]
NARROW_EDITS = [
    ("u8 t", "u8 t"), ("(u8)v", "(u16)v"), ("a(t); b(t); } else", "a(t); } else"), ("t = (u8)v; a(t); b(t); }", "t = (u8)v; b(t); a(t); }"), ("int t;", "int t; int w;"), ("(u8)v", "(u8)t"), ("a(t)", "a(t + 1)"),
    ("b(2, t)", "b(t, t)"), ("(unsigned char)", "(unsigned  char)"), ("if (c)", "if (c) x = 1; if (c)"), ("v)", "u)"), ("int v", "unsigned v"), ("a(t, 1)", "a(1, t)"), ("a(t); b(t); } else", "a(t); b(t); c(); } else"),
]
NARROW_HEADERS = ["void a(u8); void b(u8);", "void a(u8 x); void b(u8 y);", "void a(u8, int); void b(int, u8);", "void a(unsigned char, int); void b(int, unsigned char);", "void a(u16); void b(u16);",
                  "void a(u16 x); void b(u16);", "void a(u8); void a(u16); void b(u8);", "void a(int); void b(int);", ""]


def narrow_evidence(rng):
    return [rng.choice([{8: {("a", 0), ("b", 0)}, 16: {("a", 0), ("b", 0)}}, {8: {("a", 0), ("b", 1), ("a", 1)}}, {8: {("a", 0)}}, {16: {("a", 0), ("b", 0)}}, {8: set()}, {}])]


def narrow_args(rng):
    base = one(NARROW, NARROW_EDITS, narrow_evidence, NARROW_HEADERS)
    out = base(rng)
    if rng.random() < .8:
        src = out[0]
        wide = "u16" if "u16" in src else ("unsigned char" if "unsigned" in src else "u8")
        out[2] = (f"void a({wide}, int); void b(int, {wide});" if "a(t, 1)" in src else f"void a({wide}); void b({wide});") if rng.random() < .85 else rng.choice(NARROW_HEADERS)
    if rng.random() < .8:
        out[3] = rng.choice([{8: {("a", 0), ("b", 0), ("b", 1)}, 16: {("a", 0), ("b", 0), ("b", 1)}}] * 4 + [out[3]])
    return out


NOOP = [
    'void f(int v) { switch (v) { case 1: a(); break; case 3: b(); break; case 4: c(); break; default: break; } }',
    'void f(int v) { switch (v) { case 5: a(); break; case 7: b(); break; case 8: c(); break; default: break; } }',
    'void f(int v) { switch (v) { case 0x10: a(); break; case 0x12: b(); break; case 0x13: c(); break; default: break; } }',
]
NOOP_EDITS = [
    ("default: break;", "default: return;"), ("case 3", "case 2"), ("case 4", "case 5"), ("case 1:", "case 1: case 0:"), ("switch (v)", "switch (v + 1)"), ("break; default", "break; case 9: break; default"), ("{ a();", "{ switch (v) { } a();"),
    ("case 1", "case 08"), ("default:", "default :"), ("case 3: b(); break;", ""), ("case 4: c(); break;", "case 4: c(); break; case 6: break; case 8: break;"), ("0x12", "18"), ("v) {", "v) { /* x */"),
]
NOOP_VALUES = [{0}, {2}, {2, 6}, {5}, {1, 2}, {0x11}, {16}, set(), {6}, {0, 2, 5}]


MULT = [
    'int f(int a, int b, int c) { return a * 12 + b * 12 + c * 12; }',
    'int f(int a, int b) { int x; x = a * 0x18; x += b * 0x18; return x + a * 0x18; }',
    'int f(unsigned a, unsigned b, unsigned c) { return a * 12u + b * 12u + c * 12u; }',
    'int f(int a, int b, int c) {\n    int v;\n    v = a * 100;\n    v += b * 100;\n    v += c * 100;\n    return v;\n}',
]
MULT_EDITS = [
    ("b * 12", "b * 13"), ("a * 12", "a * 12L"), ("int b", "float b"), ("int c", "unsigned c"), ("return", "return sizeof(c * 12) +"), ("b * 12", "tab[b * 12]"), ("c * 12", "(c * 12)"), ("a * 0x18", "a * 24"),
    ("int a,", "int *a,"), ("b * 100", "b * 100u"), ("{ return", "{ switch (a) { case b * 12: break; } return"), ("a * 12 +", "a * 12 + 0 +"), ("int f(", "int g(int); int f("), ("x = a", "x = &a; x = a"),
]
MULT_VALUES = [{12}, {24}, {12, 24}, {100}, {13}, set(), {12, 100}]

FBITS = [
    'void f(struct P *p) { *(unsigned int *)&p->x = 0x3F800000; }',
    'void f(struct P *p) { *(u32 *)&p->y = 0x40490FDB; *(u32 *)&p->x = 0x3F800000; }',
    'void f(struct P *p) { *(unsigned *)&p->x = 0x7F7FFFFF; }',
    'void f(struct P *p) {\n    *(unsigned int *)&p->x = 0x358637BD;\n}',
]
FBITS_EDITS = [
    ("0x3F800000", "0x7F800000"), ("0x3F800000", "0x7FC00000"), ("0x3F800000", "0x80000000"), ("0x3F800000", "0"), ("0x3F800000", "0x1FFFFFFFF"), ("0x3F800000", "1065353216"), ("p->x", "p->z"), ("struct P", "struct Q"),
    ("unsigned int", "int"), ("= 0x", "= (u32)0x"), ("*(u32 *)&p->y", "p->y"), ("0x40490FDB", "0x00000001"), ("0x358637BD", "0x4E6E6B28"), ("0x358637BD", "0x00800000"), ("0x358637BD", "0x3F800001"),
    ("p->x = 0x3F800000;", "p->x = 0x3F800000; p->x = 0x3F800000;"),
]
FBIT_VALUES = [{0x3F800000}] * 4 + [{0x40490FDB}, {0x3F800000, 0x40490FDB}, {0x7F7FFFFF}, {0x358637BD}, {0x358637BD}, {0x4E6E6B28}, {0x00800000}, {0x3F800001}, {1}, {0x7F800000}, {0x80000000}, {0x1FFFFFFFF}, set()]


def float_bits_args(rng):
    import re as _re
    out = with_headers(one(FBITS, FBITS_EDITS, lambda r: [r.choice(FBIT_VALUES)]), COORD_HEADERS[:4] * 3 + COORD_HEADERS, .95)(rng)
    found = {int(x, 16) for x in _re.findall(r"0x([0-9A-Fa-f]{1,8})\b", out[0])}
    if found and rng.random() < .75:
        out[3] = found
    return out


def pick_headers(h):
    return lambda rng: rng.choice(h)


def with_headers(gen, headers, odds=.75):
    def args(rng):
        out = gen(rng)
        if rng.random() < odds:
            out[2] = rng.choice(headers)
        return out
    return args


def _py_g(name):
    return None


def named(fn, args, wrap):
    return (f"target_inline_storage_repairs.{fn}", args, wrap)


def v(rewrite, with_arg=True):
    if with_arg:
        return lambda s, n, h, a: repairs.variants(s, n, h, [(rewrite, a)])
    return lambda s, n, h: repairs.variants(s, n, h, [(rewrite, True)])


def callee_set(rng):
    return [rng.choice(CALLEES)]


_CASES = [
    named("shared_signed_return", one(SHARED, SHARED_EDITS), v(repairs.shared_signed_return, False)),
    named("split_byte_address", one(BYTEADDR, BYTEADDR_EDITS), v(repairs.split_byte_address, False)),
    named("reuse_dead_float", one(DEADFLOAT, DEADFLOAT_EDITS, callee_set), v(repairs.reuse_dead_float)),
    named("unsigned_byte_entry", one(UBYTE, UBYTE_EDITS), v(repairs.unsigned_byte_entry, False)),
    named("coordinate_blocks", with_headers(one(COORD, COORD_EDITS), COORD_HEADERS), v(repairs.coordinate_blocks, False)),
    named("pointer_volatile", with_headers(one(VOLATILE, VOLATILE_EDITS, lambda rng: [rng.choice([{"gp"}] * 5 + [{"gq"}, {"gp", "gq"}, set()])]), VOL_HEADERS, .3), v(repairs.pointer_volatile)),
    named("narrow_arm_calls", narrow_args, v(repairs.narrow_arm_calls)),
    named("missing_noop_case", one(NOOP, NOOP_EDITS, lambda rng: [rng.choice(NOOP_VALUES)]), v(repairs.missing_noop_case)),
    named("multiply_constant", one(MULT, MULT_EDITS, lambda rng: [rng.choice(MULT_VALUES)]), v(repairs.multiply_constant)),
    named("float_bits", float_bits_args, v(repairs.float_bits)),
]
FUNCTIONS = {name: args for name, args, _ in _CASES}
WRAPPERS = {name: wrap for name, _, wrap in _CASES}
