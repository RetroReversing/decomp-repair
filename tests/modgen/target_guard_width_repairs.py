"""Generators for target_guard_width_repairs: each repair gets C sources shaped as the module's tests and the repair's own pattern describe (a
non-null guarded pointer, a float member compared twice, a high-bit mask literal, a masked `|`, a record-cursor loop, a flag assigned before its
test, repeated byte stores behind a null guard, a seeded induction variable, a volatile halfword cast, a signed byte adjustment), mutated so each
branch (scope, types, aliasing, evidence mismatches) is reached. Python's `variants(source, name, header, [(repair, witness)])` is the wrapper."""
from decomprepair import target_guard_width_repairs as repairs

from . import common

HEADERS = ["", "", "", "", "struct S { float a; float b; };", "#define X 1", "extern int g;", "#define i j", "extern volatile int v;"]

NONNULL = [
    'struct Node { int first, second; }; int f(struct Node *p) { if (p) { return p->first+p->second; } return 0; }',
    'struct Node { int first, second; }; int f(struct Node *p) { if (p != NULL) { use(p->first); use(p->second); return p->first; } return 0; }',
    'struct Node { int first, second; }; int f(void) { struct Node *p; p = get(); if (p != 0) { p->first = 1; p->second = 2; } return 0; }',
]
NONNULL_EDITS = [
    ("int f(struct Node *p)", "struct Node *p; int f(void)"), ("if (p)", "use(&p); if (p)"), ("p->second", "p->third"), ("p->first", "p"), ("p->first+p->second", "p->first+p->second+q->first"),
    ("if (p)", "if (q)"), ("if (p)", "if (p && q)"), ("{ if", "{ static struct Node *p; if"), ("{ return p->first", "{ case 1: return p->first"), ("{ return p->first", "{ x: return p->first"),
    ("struct Node *p", "const struct Node *p"), ("struct Node *p", "struct Node * p"), ("struct Node *p", "Node *p"), ("p != NULL", "p!=0"), ("p != 0", "p != NULL"), ("{ if (p) {", "{ { if (p) {"),
    ("return 0; }", "return 0; } int g(struct Node *p) { return 0; }"), ("int f(", "extern struct Node *p; int f("), ("repair_body_pointer", "x"), ("int f(", "int repair_body_pointer; int f("),
    ("if (p) {", "if (p) { p->first = 1;"), ("if (p)", "while (p)"), ("{ int", "{ extern struct Node *p; int"), ("p = get();", "p = get(); p = other();"),
]
FLOATS = [
    'struct S { float x,y; }; int f(struct S *p,float a,float b) { if (p->x < a || b < p->x) { return 1; } return 0; }',
    'struct S { float x,y; }; int f(struct S *p,float a,float b) { if (a <= p->y && p->y <= b) { return 1; } return 0; }',
    'struct S { f32 x,y; }; int f(struct S *p,f32 a,f32 b) { if (p->x > a && p->x < b) { g(); } return 0; }',
]
FLOATS_EDITS = [
    ("b < p->x", "b < p->y"), ("||", "&&"), ("&&", "||"), ("float a", "int a"), ("float b", "double b"), ("f32 a", "u32 a"), ("struct S *p", "struct T *p"), ("struct S {", "struct T {"), ("float x,y;", "int x,y;"),
    ("float x,y;", "float y;"), ("{ if", "{ g(); if"), ("{ if", "{ x: if"), ("return 1; }", "return 1; } else { return 2; }"), ("a <= p->y", "a + 1 <= p->y"), ("p->x < a", "p->x < 1"),
    ("p->x < a", "a < p->x"), ("b < p->x", "p->x < b"), ("p->x", "q->x"), ("int f(", "int repair_compare_field; int f("), ("int f(", "int repair_compare_join; int f("), ("{ return 1; }", "{ return 1; } return 2;"),
    ("if (", "if ("), ("(p->x < a || b < p->x)", "((p->x < a) || (b < p->x))"), ("float x,y;", "float x; float y;"), ("{ if", "{ float a; if"),
]
MASK = [
    'extern int mask; unsigned int f(unsigned int word) { return word | (unsigned int)&mask; }',
    'extern unsigned long mask; unsigned f(unsigned word) { unsigned v; v = word & (unsigned)&mask; return v; }',
    'extern char mask[]; int f(unsigned word) { return (word ^ (u32)&mask); }',
    'extern int mask; extern int other; unsigned int f(unsigned int word) { unsigned int w; w = word | (unsigned int)&other; return w ^ (unsigned)&mask; }',
]
MASK_EDITS = [
    ("word |", "word +"), ("word |", "word ||"), ("word &", "word &&"), ("extern int mask;", "int mask;"), ("extern int mask;", "static int mask;"), ("unsigned int word", "float word"), ("unsigned int word", "int *word"),
    ("(unsigned int)&mask", "(int)&mask"), ("(unsigned int)&mask", "(unsigned int)mask"), ("(unsigned int)&mask", "(unsigned int) & mask"), ("&mask;", "&mask + 1;"), ("&mask)", "&mask);"),
    ("{ return", "{ unsigned int mask; return"), ("{ unsigned v;", "{ unsigned mask; unsigned v;"), ("word", "other"), ("f(unsigned", "f(int mask, unsigned"), ("return", "mask = 1; return"),
    ("extern int mask;", "extern int mask; extern int mask2;"), ("mask", "mask2"),
]
MASKOR = [
    'int f(unsigned int a, unsigned int b) { if ((a & 4) | (b & 8)) { g(); } return 0; }',
    'int f(int a, int b) { if ((a & 0x10) | (b & 0x20)) { g(); } return 0; }',
    'int f(int x) { int a, b; a = x; b = x + 1; if ((a & 2U) | (b & 1U)) { return 1; } return 0; }',
]
MASKOR_EDITS = [
    ("(a & 4)", "(a & 5)"), ("(b & 8)", "(b & 9)"), ("|", "||"), ("|", "&"), ("int a, unsigned int b", "float a, int b"), ("unsigned int a", "unsigned char a"), ("int a", "int *a"),
    ("{ if", "{ int a; if"), ("{ g();", "{ a = 1; g();"), ("(b & 8)", "(c & 8)"), ("(a & 4)", "a & 4"), ("(a & 4) |", "( a & 4 ) |"), ("int f(", "int a; int f("), ("(a & 0x10)", "(a & 16)"),
    ("a = x;", "a = &x;"), ("int a, b;", "int a; float b;"), ("2U", "2"),
]
CURSOR = [
    'struct R { int a; int b; }; void f(struct R *p, struct R *e) { do { p->a = 1; p->b = 2; p++; } while (p < e); }',
    'void f(int *p, int *e) { do { *(int *)(p) = 1; *(int *)(p + 1) = 2; p += 2; } while (p < e); }',
    'struct R { int a; int b; }; void f(struct R *p, int n) { int i; i = 0; do { p->a = i; p->b = i; i += 1; } while (i < n); }',
]
CURSOR_EDITS = [
    ("p++;", "p += 2;"), ("p++;", "q++;"), ("p++;", "p--;"), ("p++;", ""), ("p++;", "p++; break;"), ("p->b = 2;", ""), ("p->b = 2;", "continue;"), ("p->b = 2;", "while (1) {}"), ("p->b = 2;", "x: p->b = 2;"),
    ("do {", "do { goto l;"), ("do {", "{ do {"), ("while (p < e);", "while (p < e) ;"), ("while (p < e);", "while (p < e) { }"), ("} while", "} while"), ("void f(", "int repair_record_loop; void f("),
    ("p += 2;", "p += 2; p += 2;"), ("{ do", "{ g(); do"), ("{ do", "{ switch (x) {} do"), ("p->a = 1;", "if (p) p->a = 1;"), ("p->a = 1;", "for (;;) {}"), ("p++;", "p++ ;"),
]
FLAG = [
    'void f(int x, int y) { u8 flag; flag = x & 1; if (flag) { g(); } }',
    'void f(int x, int y) { unsigned char flag; flag = (x >> 2) & 1U; if (flag != 0) { g(y); } }',
    'int f(int x) { u8 flag; int r; r = 0; flag = x & 1; if (flag) { r = 1; } return r; }',
]
FLAG_EDITS = [
    ("u8 flag;", "u8 *flag;"), ("u8 flag;", "int flag;"), ("u8 flag;", "u8 flag; u8 flag2;"), ("flag = x & 1;", "flag = x;"), ("if (flag)", "if (flag2)"), ("if (flag)", "if (flag == 1)"), ("&flag", "flag"),
    ("g();", "use(&flag);"), ("{ u8", "{ { u8"), ("flag = x & 1;", "flag = x & 3;"), ("& 1;", "& 1u;"), ("& 1U;", "& 1;"), ("; if", "; x(); if"), ("{ g(); }", "{ g(); } else { h(); }"),
    ("void f(", "u8 flag; void f("), ("if (flag)", "while (flag)"), ("g();", "flag = 0;"), ("unsigned char flag;", "signed char flag;"), ("{ r = 1; }", "{ r = flag; }"),
]
NULLS = [
    'struct S { s16 h; u8 a; u8 b; }; void f(struct S *p) { if (p) { p->h = 1; p->a = 3; p->b = 3; } }',
    'struct S { u16 h; u8 a, b, c; }; void f(struct S *p) { if (p != NULL) { p->h = g(); p->a = 7; p->b = 7; p->c = 0; } }',
    'struct S { short h; unsigned char a; unsigned char b; }; void f(struct S *p) { if (p != 0) { p->h = 9; p->a = 0; p->b = 0; } }',
]
NULLS_EDITS = [
    ("p->b = 3;", "p->b = 4;"), ("p->b = 3;", ""), ("p->h = 1;", "p->x = 1;"), ("p->h = 1;", "p->h = 1; p->a = 3;"), ("u8 a;", "u16 a;"), ("s16 h;", "int h;"), ("s16 h;", "u8 h;"), ("struct S *p", "struct T *p"),
    ("{ p->h", "{ g(); p->h"), ("p->a = 3;", "q->a = 3;"), ("}", "} else { h(); }"), ("if (p)", "if (q)"), ("p->a = 7;", "p->a = 07;"), ("p->c = 0;", "p->c = 7;"), ("u8 a, b, c;", "u8 a, b; u16 c;"),
    ("u8 a; u8 b;", "u8 a; u16 b;"), ("p->b = 3; }", "p->b = 3; p->b = 3; }"), ("struct S {", "struct T {"), ("struct S {", "struct S { int z; }; struct S {"), ("p->a = 3;", "p->a = 3 + 1;"), ("p->b = 0;", "p->b = 0x0;"),
    ("void f(", "int repair_store_byte; void f("),
]
SEED = [
    'void f(int i, int n) { i = 4; if (i < n) { do { g(i); i++; } while (i < n); } }',
    'void f(int n) { int i; i = 0x10; if (i < n) { while (i < n) { g(i); i += 1; } } }',
    'void f(unsigned i, unsigned n) { i = 200; if (i < n) { for (; i < n; i++) { g(i); } } }',
]
SEED_EDITS = [
    ("i = 4;", "i = 0;"), ("i = 4;", "i = 300;"), ("i = 4;", "i = 5;"), ("i < n) {", "i < i) {"), ("i < n) {", "i < 9) {"), ("if (i < n) {", "if (i > n) {"), ("i++;", "i--;"), ("i++;", ""), ("do {", "{"),
    ("void f(int i,", "void f(float i,"), ("int n)", "float n)"), ("int i;", "float i;"), ("int i;", "int *i;"), ("int n)", "int n, int m)"), ("} }", "} } else { h(); }"), ("if (", "x(); if ("),
    ("i = 4;", "i = 4; i = 5;"), ("void f(", "int repair_entry_seed; void f("), ("void f(", "int repair_enter_loop; void f("), ("g(i);", "&i;"), ("i = 200;", "i = 0xC8;"), ("i = 4;", "i = 4U;"),
]
HALF = [
    'void f(void) { u16 v; v = 3; g(*(volatile u16 *)&v); }',
    'void f(int x) { unsigned short v; v = x; use(*(volatile unsigned short *)&v + 1); }',
    'int f(void) { u16 v; int r; v = 3; r = *(volatile u16 *)&v; return r; }',
]
HALF_EDITS = [
    ("volatile u16", "volatile u32"), ("volatile u16", "u16"), ("u16 v;", "u32 v;"), ("u16 v;", "u16 *v;"), ("&v", "&w"), ("g(", "h(&v); g("), ("v = 3;", "g(&v); v = 3;"), ("{ u16 v;", "{ { u16 v;"), ("*(volatile", "*(const volatile"),
    ("u16 v;", "u16 v; u16 w;"), ("void f(void) {", "u16 v; void f(void) {"), ("{ u16", "{ x: u16"), ("v = 3;", ""), ("u16 v;", "u16 v = 1;"), ("unsigned short v;", "unsigned short int v;"),
    ("*(volatile u16 *)&v", "*(volatile u16 *)&v + *(volatile u16 *)&v"), ("u16 v;", "static u16 v;"),
]
ADJUST = [
    'void f(int raw, u8 *out) { u32 t; if ((s8)raw < 0) { t = raw; t--; t = -t; out[0] = (u8)t; } }',
    'void f(int raw, struct R *r) { unsigned t; if ((signed char)raw < 0) { t = raw; t -= 1; t = -t; r->b = (unsigned char)t; } }',
    'void f(int raw, u8 *out) { u32 t; if ((s8)raw < 0) { t = raw; t--; t = -t; out[1] = (u8)t; } g(t); }',
]
ADJUST_EDITS = [
    ("(s8)", "(u8)"), ("< 0", "< 1"), ("t--;", "t++;"), ("t = -t;", "t = ~t;"), ("(u8)t", "(s8)t"), ("u32 t;", "s32 t;"), ("u32 t;", "u32 *t;"), ("int raw", "u8 raw"), ("int raw", "float raw"), ("t = raw;", "t = 1;"),
    ("g(t);", "g(u);"), ("out[0]", "*out"), ("out[0]", "out->a"), ("{ u32 t;", "{ u32 t; u32 u;"), ("void f(", "int repair_adjusted_byte; void f("), ("t = raw; t--;", "t = raw; g(); t--;"), ("(s8)raw", "(s8) raw"),
    ("t -= 1;", "t -= 2;"), ("out[0] = (u8)t;", "out[0] = (u8)t; t = 0;"), ("{ u32", "{ x: u32"), ("t--; t = -t;", "t--; t = - t;"),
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
    ("nonnull_pointer", make(NONNULL, NONNULL_EDITS, None)),
    ("fallthrough_float", make(FLOATS, FLOATS_EDITS, None)),
    ("mask_literal", make(MASK, MASK_EDITS, lambda r: r.choice([{("mask", 0xa0000000)}] * 6 + [set(), {("other", 0x80000000)}, {("mask", 1), ("other", 0xFFFFFFFF)}, {("mask", -1)}, {("mask", 0)}]))),
    ("normalized_mask_or", make(MASKOR, MASKOR_EDITS, lambda r: r.choice([{(4, 8), (0x10, 0x20), (2, 1)}] * 8 + [set(), {(4, 9)}, {(8, 4)}, {(4, 8), (2, 1)}]))),
    ("unbiased_cursor", make(CURSOR, CURSOR_EDITS, None)),
    ("embedded_flag", make(FLAG, FLAG_EDITS, None)),
    ("null_immediate", make(NULLS, NULLS_EDITS, lambda r: r.choice([{0, 3, 7, 9}] * 8 + [set(), {1}, {3, 7}, {-1}]))),
    ("split_seed", make(SEED, SEED_EDITS, lambda r: r.choice([{4, 0x10, 200}] * 8 + [set(), {5}, {4, 16}, {0}, {300}]))),
    ("ordinary_halfword", make(HALF, HALF_EDITS, None)),
    ("signed_adjust", make(ADJUST, ADJUST_EDITS, None)),
]

NO_WITNESS = ("nonnull_pointer", "fallthrough_float", "unbiased_cursor", "embedded_flag", "ordinary_halfword", "signed_adjust")


def wrap(fn):
    func = getattr(repairs, fn)
    if fn in NO_WITNESS:
        return lambda s, n, h: repairs.variants(s, n, h, [(func, True)])
    return lambda s, n, h, e: repairs.variants(s, n, h, [(func, e)])


FUNCTIONS = {f"target_guard_width_repairs.{fn}": gen for fn, gen in _CASES}
WRAPPERS = {f"target_guard_width_repairs.{fn}": wrap(fn) for fn, _ in _CASES}
