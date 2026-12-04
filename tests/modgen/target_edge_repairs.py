"""Generators for target_edge_repairs: each repair gets C sources shaped as the module's tests and the repair's own pattern describe (a continue edge
or shared step label, a float call result reuse, a halfword multiply, a duplicate unsigned bias, three packed word copies, a loop of float zeros before
a call, exchanged store arms, an interleaved packed key and field update, adjacent symbol calls), mutated so each branch (scope, types, aliasing,
labels, evidence mismatches) is reached. Python's `variants(source, name, header, [(repair, evidence)])` is the wrapper."""
from decomprepair import target_edge_repairs as repairs

from . import common

HEADERS = ["", "", "", "", "struct S { float a; float b; };", "#define X 1", "extern int g;", "#define i j", "typedef int word;", "extern volatile int v;"]

INCREMENT = [
    'void f(int n,int c) { int i; for (i=0;i<n;i++) { if (c) { continue; } use(i); } }',
    'void f(int n,int c) { int i; for (i = 0; i != 4; i += 1) { a(); if (c > 1) { continue; } use(i); } }',
    'void f(int n,int c) { int i; i=0; do { if (c) { goto step; } use(i); step: i++; } while (i<n); }',
    'void f(int n,int c) { int i; i=0; do { use(i); if (c) { goto next; } more(); next: i += 1; } while (i != n); }',
    'void f(int n,int c) { int i; for (i=0;i<n;i++) { switch (c) { case 1: if (c) { continue; } break; } use(i); } }',
]
INCREMENT_EDITS = [
    ("continue", "break"), ("continue;", "continue; continue;"), ("int i;", "unsigned i;"), ("int i;", "float i;"), ("int i;", "int i; int i;"), ("i<n", "j<n"), ("i++) {", "i--) {"),
    ("use(i);", "while (c) { use(i); }"), ("use(i);", "goto l;"), ("goto step", "goto other"), ("step:", "other:"), ("step: i++;", "step: i--;"), ("while (i<n)", "while (c<n)"),
    ("i<n", "i<8"), ("i++", "++i"), ("{ if (c)", "{ x: if (c)"), ("{ if (c)", "{ foo(); if (c)"), ("{ int", "{ int *p; int"), ("do {", "do { { "), ("} while", "} } while"),
    ("repair_check_next", "x"), ("void f(", "int repair_check_next;\nvoid f("), ("i++; } while", "i++; ; } while"),
]
FLOATCALL = [
    'float first(float); float second(float); float f(float a,float b) { float r,t; r=first(a); t=second(b); a=r; return a+t; }',
    'float first(float); float second(float); float f(float a,float b) { float r; float t; r=first(a); second(b); a=r; return a; }',
    'float first(float); float second(float); float f(float a,float b) { float r; r = first( a ); b = second(b); a = r; return a+b; }',
]
FLOATCALL_EDITS = [
    ("second(b)", "second(a)"), ("float first(float);", "double first(float);"), ("float second(float);", ""), ("float a,float b", "int a,float b"), ("float r,t;", "int r,t;"), ("a=r;", "b=r;"),
    ("a=r;", "r=a;"), ("r=first(a)", "r=first(b)"), ("t=second(b);", "t=second(b); a=1;"), ("return a+t", "return r"), ("float f(", "float f(float c,"), ("a=r", "a = r"),
    ("{ float r", "{ foo(); float r"), ("first(a);", "first(a); ;"), ("float r,t;", "float r,t; float a;"),
]
NARROW = [
    'struct S { u16 scale; }; int f(struct S *p,int lo) { int v; v=p->scale; v=lo*v; return v; }',
    'struct S { unsigned short scale; int k; }; int f(struct S *p,int lo) { int v; int w; w = lo; v = p->scale; v = w * v; return v; }',
    'struct S { s16 scale; }; int f(struct S *p,int lo) { int v; v=p->scale; v=lo*v; return v; }',
    'struct S { u16 a, scale; }; int f(struct S *p,unsigned lo) { unsigned v; v=p->scale; v=lo*v; return v; }',
]
NARROW_EDITS = [
    ("u16 scale", "s16 scale"), ("u16 scale", "int scale"), ("v=lo*v", "v=v*lo"), ("v=lo*v", "v=v*v"), ("v=lo*v", "lo=lo*v"), ("int v;", "unsigned v;"), ("int v;", "float v;"), ("int lo", "float lo"),
    ("struct S *p", "struct T *p"), ("p->scale", "q->scale"), ("p->scale", "p->k"), ("{ int v;", "{ int *v; int u;"), ("int v;", "int v; v = 0;"), ("v=p->scale;", "foo(); v=p->scale;"),
    ("return v", "return &v, v"), ("repair_scale", "x"), ("int f(", "int repair_scale;\nint f("),
]
BIAS = [
    'double f(unsigned int w) { double d; d = (double)w; if ((int)w < 0) { d += 4294967296.0; } return d; }',
    'f64 f(u32 w) { f64 d; d = (f64)w; if ((s32)w < 0) { d += 4294967296; } return d; }',
    'double f(unsigned w) { double d; d = (double) w; if ( (signed int) w < 0 ) { d += 0x1p32; } return d; }',
]
BIAS_EDITS = [
    ("unsigned int w", "int w"), ("unsigned int w", "float w"), ("double d;", "float d;"), ("double d;", "int d;"), ("(int)w < 0", "(int)w < 1"), ("(int)w", "(unsigned)w"), ("d += 4294967296.0", "d += 4294967295.0"),
    ("d += 4294967296.0", "d -= 4294967296.0"), ("d = (double)w;", "d = (double)w; w = 1;"), ("{ double d;", "{ double *d; double e;"), ("{ double d;", "{ foo(); double d;"), ("4294967296.0", "4294967296.00"),
    ("(double)w", "(float)w"), ("(int)w < 0", "(int)v < 0"),
]
PACKED = [
    'extern const u8 src[16]; void f(void) { u8 dst[16]; *(u32 *)(dst + 0) = *(const u32 *)(src + 0); *(u32 *)(dst + 4) = *(const u32 *)(src + 4); *(u32 *)(dst + 8) = *(const u32 *)(src + 8); use(dst); }',
    'extern const u8 src[20]; void f(void) { char dst[12]; *(unsigned *)(dst + 0) = *(unsigned *)(src + 4); *(unsigned *)(dst + 4) = *(unsigned *)(src + 8); *(unsigned *)(dst + 8) = *(unsigned *)(src + 12); use(dst); }',
]
PACKED_EDITS = [
    ("src[16]", "src[8]"), ("dst[16]", "dst[8]"), ("(dst + 4)", "(dst + 8)"), ("(src + 8)", "(src + 4)"), ("(dst + 4)", "(src + 4)"), ("src + 4)", "dst + 4)"), ("const u8 src", "u8 src"), ("extern const", "static const"),
    ("u8 dst", "u8 *dst"), ("u8 dst", "s16 dst"), ("; use(dst);", "; use(src);"), ("*(u32 *)(dst + 8)", "foo(); *(u32 *)(dst + 8)"), ("*(u32 *)(dst + 4)", "x = 1; *(u32 *)(dst + 4)"), ("+ 0)", "+ 08)"),
    ("u32 *)(dst + 8)", "u16 *)(dst + 8)"), ("{ u8 dst[16];", "{ u8 dst[16]; u8 dst2[3];"), ("(src + 0)", "(src + 0x0)"), ("void f(void) {", "void f(void) { u8 *src;"), ("(dst + 0)", "(dst+0)"),
]
ZERO = [
    'extern void g(int, int, int, int, float); void f(struct S *p, int n) { int i; for (i = 0; i < n; i++) { p->a = 0.0f; p->b = 0.0f; } g(1, 2, 3, 4, 0.0f); }',
    'extern void g(int, int, int, int, float x); void f(struct S *p, int n) { int i; do { p[i].a = 0.0F; p[i].b = 0.0f; i++; } while (i < n); g(1, 2, 3, 4, 0.0f); }',
    'extern void g(int, int, int, int, float, int); void f(struct S *p, int n) { int i; for (i = 0; i < n; i++) { p->a = 0.0f; p->b = 0.0f; p->c = 0.0f; } g(n, 2, 3, 4, 0.0f, 0); }',
]
ZERO_EDITS = [
    ("g(1, 2, 3, 4, 0.0f)", "g(1, 2, 3, 0.0f, 4)"), ("g(1, 2, 3, 4, 0.0f)", "g(1, 2, 3, 4, 1.0f)"), ("g(1, 2, 3, 4, 0.0f)", "g(1, 2, 3, 4, 0.0f + 0.0f)"), ("g(1, 2, 3, 4, 0.0f)", "g(1, 2, 3, 4, 0.0f, 0.0f)"),
    ("g(1, 2, 3, 4, 0.0f);", "h(); g(1, 2, 3, 4, 0.0f);"), ("float);", "double);"), ("float);", "int);"), ("int, int, int, int, float", "int, float"), ("p->b = 0.0f;", "p->b = 1.0f;"), ("p->b = 0.0f;", ""),
    ("p->a = 0.0f;", "p->a = 0;"), ("int i;", "float i;"), ("i < n", "i < 4"), ("for (i = 0; i < n; i++)", "while (i < n)"), ("while (i < n);", "while (i < n) ;"), ("extern void g", "void g"),
    ("{ int i;", "{ foo(); int i;"), ("{ p->a", "{ x(); p->a"), ("void f(", "int repair_zero;\nvoid f("), ("p->a = 0.0f;", "p->a = 0.0f; p->a = 0.0f;"), ("(int, int", "(int , int"),
]
EXCHANGE = [
    'void f(int c, struct S *s) { int a; if (c == 0) { a = 1; goto out; } a = 2; out: s->x = a; }',
    'void f(int c, struct S *s) { int a; if (c != 0) { a = foo(); goto done; } a = 7; done: *s = a; }',
    'void f(int c, int *s) { int a; if (c == 0) { a = 1; goto out; } a = 2; out: *s = a; }',
]
EXCHANGE_EDITS = [
    ("c == 0", "c == 1"), ("c == 0", "c < 0"), ("c == 0", "c==0"), ("goto out;", "goto other;"), ("out: s", "other: s"), ("out: s->x = a", "out: s->x = c"), ("a = 2;", "a = 2; goto out;"), ("a = 2;", "a = 2; b = 3;"),
    ("a = 1;", "a = 1; b = 3;"), ("{ int a;", "{ foo(); int a;"), ("out: s->x", "out: x = 1; s->x"), ("goto out; }", "goto out; } goto out;"), ("a = 1", "b = 1"), ("a = 2; out", "b = 2; out"),
    ("c == 0", "c.x == 0"), ("{ int a;", "{ goto l; int a;"),
]
KEY = [
    'void f(unsigned int w, const u8 *p, unsigned *o) { unsigned int k; k = (w >> 8) | ((p[0]) << 16) | ((p[1]) << 24); *o = k; }',
    'void f(u32 w, unsigned char *p, unsigned *o) { int k; k = (w >> 0x10) | ((p[2]) << 8) | ((p[3]) << 0); *o = k; }',
]
KEY_EDITS = [
    ("w >> 8", "w >> 9"), ("p[0]", "p[4]"), ("<< 16", "<< 17"), ("<< 24", "<< 25"), ("p[1]", "p[2]"), ("unsigned int w", "int w"), ("unsigned int k", "float k"), ("unsigned int k", "unsigned char k"),
    ("const u8 *p", "u8 q"), ("const u8 *p", "const char *p"), ("(p[0])", "p[0]"), ("(p[1])", "(q[1])"), ("{ unsigned int k;", "{ foo(); unsigned int k;"), ("k = (w", "k = ( w"), ("w >> 8", "w >> 08"),
    ("void f(", "int repair_key_0;\nvoid f("), ("*o = k", "*o = k; k = 2"),
]
FIELD_ = [
    'struct S { float t; s16 a; u16 b; }; void f(struct S *p, float d) { p->t -= d; p->a = 1; p->b = 2; }',
    'struct S { f32 t; short a; unsigned short x, b; }; void f(struct S *p, f32 d) { p->t -= d; p->a = 1; p->b = 0x10; }',
    'struct S { float t; s16 a; s16 b; }; void f(struct S *p, float d) { p->t -= d;\n    p->a = 1;\n    p->b = 2; }',
]
FIELD_EDITS = [
    ("float t;", "int t;"), ("s16 a;", "int a;"), ("u16 b;", "float b;"), ("p->a = 1", "p->t = 1"), ("p->b = 2", "p->a = 2"), ("p->t -= d", "p->t += d"), ("float d", "int d"), ("struct S *p", "struct T *p"),
    ("struct S {", "struct T {"), ("{ p->t", "{ foo(); p->t"), ("p->a = 1; p->b = 2;", "p->a = 1;"), ("p->a = 1;", "p->a = 1; p->c = 1;"), ("p->a = 1", "p->a = d"), ("p->t", "q->t"), ("void f(", "int repair_field;\nvoid f("),
    ("short a;", "char a;"),
]
ADJ = [
    'extern int sym; extern int nb; void f(void) { first(&sym); second(&sym); }',
    'extern struct R sym; extern volatile int nb; void f(int x) { first(x, &sym); mid(); second(&sym, 1); }',
    'extern int sym; extern int nb; void f(void) { first(&sym); second(&sym); second(&sym); }',
]
ADJ_EDITS = [
    ("extern int nb;", ""), ("extern int sym;", ""), ("first(&sym)", "first(&nb)"), ("second(&sym)", "second(sym)"), ("second(&sym)", "second(&sym2)"), ("void f(void) {", "void f(void) { nb = 1;"),
    ("first(&sym);", "first(&sym); first(&sym);"), ("first(&sym); second", "second(&sym); first"), ("first(&sym)", "first( & sym )"), ("(&sym);", "(&sym, &sym);"), ("first(&sym);", "(void)first(&sym);"),
    ("extern int nb;", "extern int nb, z;"), ("extern int nb;", "static int nb;"), ("extern int sym;", "extern int sym[4];"), ("mid();", "second(&sym);"),
]


def src_for(rng, seeds, edits, rounds=(0, 0, 0, 0, 1, 1, 2)):
    src = common.mutate(rng, rng.choice(seeds), edits, rounds=rounds)
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    return src


def make(seeds, edits, evidence, headers=HEADERS):
    def gen(rng):
        a = [src_for(rng, seeds, edits), "f" if rng.random() < .96 else "g", rng.choice(headers)]
        if evidence is not None:
            a.append(evidence(rng))
        return a
    return gen


_CASES = [
    ("increment_edge", make(INCREMENT, INCREMENT_EDITS, None)),
    ("float_call_reuse", make(FLOATCALL, FLOATCALL_EDITS, lambda r: r.choice([{("first", "second")}] * 6 + [set(), {("first", "other")}, {("second", "first")}, {("first", "second"), ("a", "b")}]))),
    ("narrow_multiply", make(NARROW, NARROW_EDITS, None)),
    ("duplicate_bias", make(BIAS, BIAS_EDITS, None)),
    ("packed_copy", make(PACKED, PACKED_EDITS, None)),
    ("saved_float_zero", make(ZERO, ZERO_EDITS, lambda r: r.choice([{"g"}] * 6 + [set(), {"h"}, {"g", "h"}]))),
    ("exchange_store_arms", make(EXCHANGE, EXCHANGE_EDITS, None)),
    ("packed_key", make(KEY, KEY_EDITS, lambda r: r.choice([{(8, 0, 16, 1, 24)}] * 3 + [{(16, 2, 8, 3, 0)}] * 3 + [set(), {(8, 0, 16, 1, 25)}, {(1, 2, 3, 4, 5)}]))),
    ("interleaved_field", make(FIELD_, FIELD_EDITS, None)),
    ("adjacent_call", make(ADJ, ADJ_EDITS, lambda r: r.choice([{("first", "second", "sym", "nb", 4)}] * 6 + [set(), {("first", "second", "sym", "nb", -8)}, {("first", "second", "nb", "sym", 4)},
                                                                    {("first", "mid", "sym", "nb", 4)}, {("a", "b", "sym", "nb", 1), ("first", "second", "sym", "nb", 4)}]))),
]


def wrap(fn):
    func = getattr(repairs, fn)
    if fn in ("increment_edge", "narrow_multiply", "duplicate_bias", "packed_copy", "exchange_store_arms", "interleaved_field"):
        return lambda s, n, h: repairs.variants(s, n, h, [(func, True)])
    return lambda s, n, h, e: repairs.variants(s, n, h, [(func, e)])


FUNCTIONS = {f"target_edge_repairs.{fn}": gen for fn, gen in _CASES}
WRAPPERS = {f"target_edge_repairs.{fn}": wrap(fn) for fn, _ in _CASES}
