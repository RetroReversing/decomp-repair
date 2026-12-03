"""Generators for target_memory_schedule_repairs: one per repair (Python's `variants` takes the repair function itself, so each runs
through `variants(source, name, header, [(repair, witness)])`)."""
from decomprepair import target_memory_schedule_repairs as repairs

from . import common

HEADERS = ["", "", "", "", "extern int work(void);", "#define p 1", "volatile int q;", "struct P { f32 x; f32 y; f32 z; };"]


def one(sources, edits, evidence=None, headers=HEADERS, header_odds=.3):
    def args(rng):
        src = common.mutate(rng, rng.choice(sources), edits, rounds=(0, 0, 0, 1, 1, 2))
        if rng.random() < .02:
            src = src.replace("}", "", 1)
        header = rng.choice(headers) if rng.random() < header_odds else ""
        return [src, "f" if rng.random() < .96 else "g", header, *(evidence(rng, src) if evidence else [])]
    return args


INDEXED = [
    'int f(int i, int j) { return *(int *)((char *)&tab + 8 + (i * 4)) + (j * 4); }',
    'int f(int i, int j) { return *(s32 *)((char *)&D_8000 + 0x10 + (i * 8)) + (j * 2); }',
    'int f(int i, int j) {\n    return *(unsigned int *)((char *)&tab + 4 + (i * 4))\n        + (j * 4);\n}',
]
INDEXED_EDITS = [
    ("(char *)", "(unsigned char *)"), ("+ (j * 4)", "+ (j * k)"), ("+ (j * 4)", "+ j"), ("* 4)", "* 4) + 1"), ("&tab", "tab"), ("return", "x = 1; return"), ("int *)", "float *)"), ("+ (i * 4)", "+ i"), ("(j * 4);", "(j * 4) + 2;"),
    ("int f", "int work(void); int f"), ("{ return", "{ if (i) return *(int *)((char *)&tab + 8 + (i * 4)) + (j * 4); return"), ("(char *)&tab", "(char *)&tab2"), ("i, int j", "int k, int j"),
]
IDX_HEADERS = ["", "", "", "#define tab 1", "volatile int tab[4];", "extern volatile int D_8000;", "typedef volatile int vint;", "extern int tab[8];", "#define j 3", "volatile int *i;", "typedef int volatile t_vol;"]


MIDDLE = [
    'extern void *volatile current; void f(void) { void *p; p=current; use(p); p=current; *(int *)((unsigned char *)p+8)|=32; p=current; use(p); }',
    'extern void *volatile current;\nvoid f(void) {\n    void *p;\n    p = current;\n    use(p);\n    p = current;\n    *(unsigned int *)((char *)p + 8) |= 0x20;\n    p = current;\n    use(p);\n}',
    'extern struct S *volatile current; void f(void) { struct S *p; p=current; p=current; *(s32 *)((u8 *)p+12)|=1; p=current; use(p); }',
]
MIDDLE_EDITS = [
    ("volatile ", ""), ("+8)", "+12)"), ("|=32", "|=0x40"), ("p=current; use(p); p=current;", "p=current; p=current;"), ("void *p;", "void *p, *q;"), ("current", "other"), ("p+8", "p+8+0"), ("void f(void) {", "void f(void) { goto x;"),
    ("use(p); }", "use(p); use(current); }"), ("*(int *)", "*(float *)"), ("unsigned char", "short"), ("void *p;", "void *p; void *q = &p;"), ("void f", "#define p 1\nvoid f"), ("extern void", "static void"), ("+ 8)", "+ 0x8)"),
    ("|= 0x20;", "|= 0x20u;"), ("p = current;\n    use(p);", "p = current;"),
]


def middle_ev(rng, src):
    return [rng.choice([{("current", 8)}] * 3 + [{("current", 12)}, {("other", 8)}, {("current", 8), ("zzz", 1)}, set()])]


ZERO = [
    'void f(unsigned char *p) { *(short *)(p+8)=*(int *)(p+4)=*(short *)(p+2)=0; }',
    'void f(u8 *p) { *(s16 *)(p + 0x10) = *(s32 *)(p + 0xC) = *(s16 *)(p + 0xA) = 0; }',
    'void f(char *p) {\n    *(signed short *)(p + 8) = *(int *)(p + 4) = *(short *)(p + 2) = 0;\n}',
]
ZERO_EDITS = [
    ("unsigned char *p", "int *p"), ("unsigned char *p", "short *p"), ("(p+4)", "(q+4)"), ("(short *)(p+2)", "(short *)(p+3)"), ("=0;", "=1;"), ("(int *)", "(long *)"), ("*(short *)(p+8)=", "x=*(short *)(p+8)="),
    ("void f(", "void f(int q, "), ("(p+8)", "(p+ 8)"), ("char *p", "const char *p"), ("(s16 *)", "(unsigned short *)"), ("{ *", "{ p++; *"), ("short", "int"),
]


def zero_ev(rng, src):
    return [rng.choice([{(2, 4, 8)}] * 2 + [{(0xA, 0xC, 0x10)}] * 2 + [{(2, 8, 4)}, {(2, 4, 8), (1, 2, 3)}, set()])]


MASK = [
    'void f(void) { unsigned int a[4]; init(a); use((a[0]&0xffffff)); }',
    'void f(void) {\n    unsigned a[8];\n    init(a);\n    use((a[3] & 0xFF));\n}',
    'void f(int n) { u32 a[2]; init(a); if (n) { use((a[1] & 0xFFFF)); } }',
]
MASK_EDITS = [
    ("a[0]", "a[4]"), ("a[0]", "b[0]"), ("unsigned int", "int"), ("unsigned int", "u32"), ("0xffffff", "0xffff"), ("0xffffff", "0x08"), ("use((", "use(("), ("a[1]", "a[2]"), ("a[3]", "a[8]"), ("use(", "foo("), ("{ unsigned", "{ { unsigned"),
    ("use((a[0]&0xffffff));", "use(a[0]&0xffffff);"), ("init(a);", "init(a); a[0] = 1;"), ("a[4];", "a[4]; int b;"), ("void f", "int use(int);\nvoid f"),
]


def mask_ev(rng, src):
    return [rng.choice([{0xffffff}] * 2 + [{0xFF}, {0xFFFF}, {0xFFFF, 0xFF}, {8}, {0x8}, set()])]


FLOAT = [
    'void f(struct P *p) { p->x = p->y + 1.0f; p->y = p->z + 2.0f; }',
    'void f(struct P *p) {\n    p->x = p->y + 1.5f;\n    p->y = p->z + 2.5f;\n}',
    'void f(struct P *p, struct P *q) { p->x = p->y + 1.0f; p->z = p->x + 2.0f; p->y = q->z + 3.0f; }',
]
FLOAT_EDITS = [
    ("1.0f", "1.0"), ("1.0f", "1"), ("p->z", "p->x"), ("p->y +", "p->x +"), (";\n", "; foo();\n"), ("p->x =", "x ="), ("+ 2.0f", "+ -2.0f"), ("struct P *p", "struct Q *p"), ("; p->z", "; q->z"), ("1.0f;", "1.0f; p->z = 0.0f;"),
    ("p->z = p->y", "p->z = q->y"), ("2.5f", "2.5F"), ("+ 1.0f", "+ 1.0f + 1"), ("q->y", "p->y"), ("p->x = q->y", "p->x = p->y"),
]
FLOAT_HEADERS = ["struct P { f32 x; f32 y; f32 z; };", "struct P { f32 x; f32 y; f32 z; };", "struct P { float x, y, z; };", "struct P { f32 x; f32 y; s32 z; };", "struct P { f32 x; };", ""]


STORE = [
    'void f(struct P *p, int a) { p->x = 1; a += 2; a -= b; p->y = a; p->z = 3; }',
    'void f(struct P *p) { int a; int b; p->x = a; a += 1; b -= 2; p->y = b; p->z = 5; }',
    'void f(struct P *p, int a) {\n    p->x = a;\n    a += 4;\n    p->y = a;\n    p->z = 0;\n}',
]
STORE_EDITS = [
    ("p->z", "p->x"), ("p->y", "q->y"), ("a += 2;", "a += 2; a += 3; a += 4; a += 5;"), ("a += 2;", ""), ("int a; int b;", "float a; int b;"), ("int a", "float a"), ("{ int a;", "do { int a;"), ("p->x = a;", "p->x = a; do {"),
    ("a += 1;", "a *= 1;"), ("; b -= 2;", "; &b; b -= 2;"), ("p->x =", "p->x = (int)"), ("p->z = 5;", "p->z = 5; p->z = 6;"), ("a -= b;", "a -= 1;"), ("int a;", "int a, c;"), ("int a;", "int a = 0;"),
]
STORE_HEADERS = ["struct P { int x; int y; int z; };", "struct P { int x; int y; int z; };", "", "struct P { int x; int y; };"]


NARROW = [
    'void f(struct R *d, struct R *s, int n) { u16 k; k = (u16)n; if (n > 1) { *d = *s; use(k); } }',
    'void f(int *d, int *s, int n) { unsigned short k; int m; k = (unsigned short)n; if (m) { *d = *s; use(k); } }',
    'void f(int *d, int *s, int n) {\n    u16 k;\n    k = (u16)n;\n    if (n != 0) {\n        *d = *s;\n        use(k);\n    }\n}',
]
NARROW_EDITS = [
    ("use(k)", "use(n)"), ("u16 k;", "u32 k;"), ("(u16)n", "(u8)n"), ("(u16)n", "(unsigned short)n"), ("use(k); }", "use(k); } use(k);"), ("if (n > 1) {", "if (k) {"), ("{ *d = *s;", "{ k = 1; *d = *s;"), ("int n)", "float n)"),
    ("*d = *s;", "d = s;"), ("u16 k;", "u16 k; u16 *z = &k;"), ("n > 1", "n > 1 && k"), ("int m;", "u16 m;"), ("k = (u16)n;", "k = (u16)n; n = 2;"),
]


DEFAULT = [
    'void f(int c) { unsigned i; int out; switch (c) { case 1: goto scaled; default: out = 0; goto done; } scaled: out = i << 2; done: use(out); }',
    'void f(int c) {\n    u32 i, j;\n    s32 out;\n    switch (c) {\n    case 1:\n        goto scaled;\n    default:\n        out = 0;\n        goto done;\n    }\n    scaled:\n    out = i << 3;\n    done:\n    use(out);\n}',
]
DEFAULT_EDITS = [
    ("i << 2", "i << 3"), ("i << 2", "out << 2"), ("unsigned i;", "int i;"), ("goto done;", "goto scaled;"), ("scaled:", "other:"), ("out = 0;", "out = 1;"), ("use(out);", "use(out); use(i);"), ("switch (c) {", "{ switch (c) {"),
    ("done:", "done: i = 1;"), ("u32 i, j", "u32 i"), ("void f", "#define i 1\nvoid f"), ("i << 2", "i << 0x2"), ("scaled: out", "scaled: { out"), ("out = i", "out = (int)i"), ("case 1:", "case 1: i++;"),
]


def default_ev(rng, src):
    return [rng.choice([{2}] * 2 + [{3}] * 2 + [{2, 3}, {4}, set()])]


PACKED = [
    'extern const u8 src[16]; void f(void) { u8 dest[16]; *(unsigned int *)(dest + 4) = *(const unsigned int *)(src + 8); use(dest); }',
    'extern const unsigned char src[32];\nvoid f(void) {\n    unsigned char dest[12];\n    *(u32 *)(dest + 0) = *(u32 *)(src + 4);\n    use(dest);\n}',
]
PACKED_EDITS = [
    ("dest[16]", "dest[6]"), ("src[16]", "src[10]"), ("dest + 4", "dest + 8"), ("src + 8", "src + 16"), ("extern const", "extern"), ("u8 dest", "char dest"), ("dest + 4", "src + 4"), ("use(dest);", "use(dest); u8 *dest2 = dest;"),
    ("void f(void) {", "void f(void) { { "), ("u8 dest", "u8 *dest"), ("(u32 *)", "(u16 *)"), ("(const unsigned int *)", "(unsigned int *)"), ("dest[12]", "dest[4]"), ("*(unsigned int *)(dest + 4) =", "*(unsigned int *)(dest + 4) = 1; *(unsigned int *)(dest + 4) ="),
]


def packed_ev(rng, src):
    return [rng.choice([{(8, 4)}, {(4, 0)}, {(8, 4), (4, 0)}, {(4, 8)}, {(16, 4)}, set()])]


INLINE = [
    'static inline void h(int a, int b, int c, volatile unsigned char *d) { *d = a; }\nvoid f(void) { h(4, 2, 32, &base); }',
    'extern unsigned char base; void f(void) { volatile unsigned char *p=&base; int i=4; int step=2; int end=32; for (;i<end;i+=step) { p[i]=0; } }',
    'extern unsigned char base;\nvoid f(void) {\n    volatile unsigned char *p = &base;\n    int i = 4;\n    int step = 2;\n    int end = 32;\n    for (; i < end; i += step) {\n        p[i] = 0;\n    }\n}',
    'static inline void h(int a, int b, int c, int d) { }\nvoid f(void) { h(4, 2, 32, g); }',
]
INLINE_EDITS = [
    ("p[i]=0", "p[i]=unknown"), ("int end=32;", "int end=33;"), ("int step=2;", "int step=4;"), ("volatile unsigned char *p", "unsigned char *p"), ("int i=4", "volatile int i=4"), ("for (;", "return; for (;"), ("{ p[i]=0; }", "{ if (i) break; p[i]=0; }"),
    ("h(4, 2, 32, &base)", "h(4, 2, 32, 5)"), ("h(4, 2, 32, &base)", "h(4, 4, 32, &base)"), ("h(4, 2, 32, &base)", "h(4, 2, 32, &base); h(1, 2, 3, &base)"), ("void f(void)", "static void f(void)"), ("void f(void)", "int f(void)"),
    ("static inline", "static"), ("int a, int b", "int a"), ("volatile unsigned char *d", "unsigned char *d"), ("&base", "base"), ("&base", "&base[0]"), ("void f(void) {", "void f(void) { int z = 1;"), ("int i = 4;", "int i = 4; int pad = 9;"),
    ("int a, int b, int c, volatile", "int a, int b, int c, int e, volatile"), ("f(void) {", "f(void) { { "),
]
INLINE_ORDERS = [[(4, 2, 32, None)], [(32, 4, 2, None)], [(2, 4, 32, None)], [(4, 2, None, 32)], [(None, 2, 4, 32)], [(4, 2, 32, None), (2, 4, 32, None)], [(1, 2, 3, None)], [(4, 4, 32, None)], []]


def inline_ev(rng, src):
    return [rng.choice(INLINE_ORDERS)]


NULLEP = [
    'int f(struct S *p) { use(1); if (!p) return 0; return 5; }',
    'int f(int *p, int n) {\n    if (p == 0) {\n        return 0;\n    }\n    return n;\n}',
    'signed int f(char *p) { if (p == NULL) return 0; return 7; }',
    's32 f(void *p) { if (!p) { return 0; } return 3 + 4; }',
]
NULLEP_EDITS = [
    ("int f", "unsigned f"), ("int f", "void f"), ("int f", "static int f"), ("int f", "static s32 f"), ("struct S *p", "struct S p"), ("!p", "p"), ("return 0;", "return 1;"), ("return 5;", "return;"), ("use(1);", "if (n) {"),
    ("p == 0", "p != 0"), ("return n;", "return n; }"), ("if (!p)", "if (!q)"), ("return 7;", "return 7; return 8;"), ("{\n        return 0;\n    }", "{ return 0; } else { n++; }"), ("s32 f", "int f"), ("p == NULL", "p == 0"), ("int n)", "int n) {"),
]


def sched(fn, with_arg=True):
    if with_arg:
        return lambda s, n, h, a: repairs.variants(s, n, h, [(fn, a)])
    return lambda s, n, h: repairs.variants(s, n, h, [(fn, True)])


def named(fn, args, wrap):
    return (f"target_memory_schedule_repairs.{fn}", args, wrap)


def with_header(gen, headers, odds=.8):
    def args(rng):
        out = gen(rng)
        if rng.random() < odds:
            out[2] = rng.choice(headers)
        return out
    return args


def indexed_args(rng):
    out = one(INDEXED, INDEXED_EDITS)(rng)
    if rng.random() < .3:
        out[2] = rng.choice(IDX_HEADERS)
    return out


_CASES = [
    named("indexed_load_before_arithmetic", indexed_args, sched(repairs.indexed_load_before_arithmetic, False)),
    named("middle_reload", one(MIDDLE, MIDDLE_EDITS, middle_ev, ["", "extern void *volatile current;", "#define p 2", "#define current 1"], .15), sched(repairs.middle_reload)),
    named("zero_chain", one(ZERO, ZERO_EDITS, zero_ev), sched(repairs.zero_chain)),
    named("stack_mask", one(MASK, MASK_EDITS, mask_ev), sched(repairs.stack_mask)),
    named("float_loads", with_header(one(FLOAT, FLOAT_EDITS), FLOAT_HEADERS, .9), sched(repairs.float_loads, False)),
    named("store_scopes", with_header(one(STORE, STORE_EDITS), STORE_HEADERS, .9), sched(repairs.store_scopes, False)),
    named("post_copy_narrow", one(NARROW, NARROW_EDITS), sched(repairs.post_copy_narrow, False)),
    named("default_scale", one(DEFAULT, DEFAULT_EDITS, default_ev), sched(repairs.default_scale)),
    named("packed_word", with_header(one(PACKED, PACKED_EDITS, packed_ev), ["", "extern const u8 src[16];", "extern const unsigned char src[32];", "extern const u8 src[4];"], .3), sched(repairs.packed_word)),
    named("inline_invariants", with_header(one(INLINE, INLINE_EDITS, inline_ev), ["", "extern unsigned char base;"], .2), sched(repairs.inline_invariants)),
    named("null_epilogue", one(NULLEP, NULLEP_EDITS), sched(repairs.null_epilogue, False)),
]
FUNCTIONS = {name: args for name, args, _ in _CASES}
WRAPPERS = {name: wrap for name, _, wrap in _CASES}
