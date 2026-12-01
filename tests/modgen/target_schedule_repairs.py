"""Generators for target_schedule_repairs: each repair gets C sources shaped as its docstring and the module's tests describe (a staged shift,
a clamp fallback and its goto form, a shared zero label, adjacent float stores, a masked compare, a previous record, a guarded reciprocal, a float
word store, a selector byte, a volatile record pointer), mutated so each branch (type, scope, aliasing, macros) is reached, with the evidence sets
varied. Python's `variants(source, name, header, [(repair, args)])` is the wrapper; the Rust answers per repair name."""
from decomprepair import target_schedule_repairs as repairs

from . import common

HEADERS = ["", "", "", "", "struct S { float a; float b; };", "#define X 1", "extern int g;", "#define a 1", "typedef int word;", "extern volatile int v;"]

OFFSET = [
    'int *f(int i,int **table) { int offset=(i<<2)+i; int *p=table[0]; offset=(offset<<2)-20; return p+offset; }',
    'int *f(int i,int **table) { int offset; int *p=table[i]; offset=i*5; offset=(offset<<3)-8; return p+offset; }',
    'unsigned *f(unsigned i,unsigned **table) { unsigned offset=(i<<2)+i; unsigned *p=table[0]; offset=(offset<<2)-20; return p+offset; }',
    'int f(int i,int *q) { int off=(i<<1)*i; int w=q->x; off=(off<<4)-1; return w+off; }',
]
OFFSET_EDITS = [
    ("table[0]", "table[offset]"), ("<<2)-20", "<<3)-20"), ("(i<<2)+i", "i+i"), ("(i<<2)+i", "(i<<2)+i++"), ("(i<<2)+i", "(i<<2)+*q"), ("(i<<2)+i", "(i<<2)+offset"),
    ("int offset=", "long offset="), ("int offset=", "offset="), ("int *p=", "int *p; p="), ("return p+offset", "return &offset, p+offset"), ("int offset", "int offset, *r"),
    ("(i<<2)+i", "(j<<2)+i"), ("int i", "float i"), ("(i<<2)", "(i<<2)*(i)"), ("-20", "-0x14"), ("-20", "- 20"), ("<<2)-", "<< 2 ) - "), ("int *p=table[0];", "p=table[0];"),
    ("f(int i", "f(char i"), ("{ int", "{ goto z; int"),
]
CLAMP = [
    'void f(float x,int *p) { int a; a=1; if (x == 0) { goto out; } a=(unsigned int)x; out: *p=a; }',
    'void f(float x,int *p) { int a; a=1; if (x < 1.0f) { a=(unsigned int)x; } *p=a; }',
    'void f(float x,int *p) { unsigned a; a=0; if (x > 3) { a=(unsigned)(x * 2); } p[1]=a; }',
    'void f(float x,struct S *p) { int a; a=2; if (x != 0) { a=(unsigned int)x; } p->a=a; }',
    'void f(float x,int *p) { int a; a=1; if (x == 0) { goto out; } a=(unsigned int)x; out: p->a=a; }',
]
CLAMP_EDITS = [
    ("a=1", "a=2"), ("a=1", "a=0x1"), ("a=1", "a=08"), ("x == 0", "a == 0"), ("(unsigned int)x", "(unsigned int)a"), ("(unsigned int)x", "(int)x"), ("*p=a", "*p=x"), ("*p=a", "q=a"),
    ("*p=a;", "foo(); *p=a;"), ("int a;", "float a;"), ("int a;", "int a; int a;"), ("goto out;", "goto other;"), ("out:", "other:"), ("{ int a;", "{ int *a;"), ("a=1;", "a=1; ;"),
    ("(unsigned int)x", "(unsigned int)(x)"), ("(unsigned int)x", "(unsigned int)q()"), ("x < 1.0f", "x < a"), ("a=1", "b=1"),
]
SHARED = [
    'int f(int i,int n) { int a; if (i<n) { a=0; goto out; } if (n != 0) { a=n; goto out; } a=0; out: return a; }',
    'int f(int i,int n) { int a; if (i<n) { a=0u; goto done; } while (n) { n--; } a=0; done: return a; }',
    'int f(int i,int n) { int a; if (i<n) { a=0; goto out; } if (n != NULL) { a=n; } { a=0; } out: return a; }',
    'int f(int i,int n) { int a; if (i<n) { a=0; goto out; } if (n != 0) { a=n; goto out; } a=0;\nout: return a; }',
]
SHARED_EDITS = [
    ("a=0; out", "a=2; out"), ("out: return a", "out: return n"), ("goto out; }", "goto out; } int q;"), ("n != 0", "n != 1"), ("{ a=0; goto", "{ a=1; goto"), ("int a;", "float a;"),
    ("int a;", "int a, b;"), ("a=0; out", "a=0u; out"), ("repair_absent", "repair_absent2"), ("{ int a;", "{ int *a;"), ("goto out;", "goto  out ;"), ("while (n)", "while (m)"),
    ("if (i<n)", "if (i<n) ;"), ("a=0;", "a=0; a=0;"), ("n != 0", "n"),
]
STORE = [
    'void f(struct S *s,float x,float y) { s->a = x; s->b = y; }',
    'void f(struct S *s,float x,float y) { float t; t = x; s->a = t; s->b = y; }',
    'void f(struct S *s,f32 x,f32 y) { s->a = x;  s->b = y; }',
    'void f(struct S *s,float x,float y) { s->a = x; s->a = y; }',
    'void f(struct S *s,int x,float y) { s->a = x; s->b = y; }',
]
STORE_EDITS = [
    ("s->b", "t->b"), ("s->b = y;", "s->b = y; do { } while (0);"), ("float y", "int y"), ("float x", "double x"), ("f32 x", "float x"), ("{ s->a", "{ foo(); s->a"), ("{ s->a", "{ x: s->a"),
    ("s->a = x;", "s->a = x; s->c = y;"), ("s->a = x;", "s->a = x + 1;"), ("s->b = y;", "s->b = 1;"), ("{ s->a", "{ float x; s->a"), ("s->a = x; ", "s->a = x; /* c */ "),
]
MASK = [
    'int f(int n, unsigned count) { int i; for (i = 0; (count & 0xFFFF) < n; i++) { count++; } return i; }',
    'int f(unsigned count) { int i; for (i = 0; (count & 65535) < limit; i++) { count++; } return i; }',
    'int f(unsigned count, unsigned n) { int i; while ((count&0xffff) < n) { count++; } return i; }',
    'int f(int n, int count) { while ((count & 0xFFFFU) < n) { count++; } return 0; }',
]
MASK_EDITS = [
    ("0xFFFF", "0xFFF"), ("0xFFFF", "0xfffful"), ("int n", "unsigned n"), ("int n", "char n"), ("unsigned count", "int *count"), ("limit", "n"), ("limit", "other"), ("(count & ", "(count2 & "),
    ("return i", "return &count"), ("int f(", "extern int limit;\nint f("), ("int f(", "int f(int limit, "), ("count++", "count = n"), ("< n;", "< n );"), ("< n)", "< n )"),
]
MASK_HEADERS = ["", "extern int limit;", "extern unsigned limit;", "extern signed int limit;", "#define limit 4", "extern s32 limit;"]
PREVIOUS = [
    'struct R { int a; }; int f(struct R *tab, int i) { return g(&tab[i - 1]); }',
    'int f(const struct R *tab, int i) { int x; x = h(&tab[i - 1]); return x; }',
    'int f(R *tab, s32 i) { return g(&tab[i - 1]); }',
    'int f(struct R *tab, unsigned i) { return g(&tab[i - 1]); }',
]
PREVIOUS_EDITS = [
    ("tab[i - 1]", "tab[i - 2]"), ("tab[i - 1]", "tab[i]"), ("int i", "unsigned i"), ("int i", "int *i"), ("struct R *tab", "struct R **tab"), ("{ return", "{ struct R *tab; return"),
    ("{ return", "{ int tab; return"), ("return g(", "return k + g("), ("tab[i - 1]", "tab[ i-1 ]"), ("struct R *tab", "struct R * tab"), ("int f(", "int j; int f("),
]
NUMERATOR = [
    'float f(int n, float d) { if (n > 0) { float r; int i; for (i = 0; i < n; i++) { r = 1.0f / d; } } return 0; }',
    'float f(int n, float d) { if (n > 0) { while (n--) { d = 1.0F / n + 1.0f / d; } } return d; }',
    'float f(int n, float d) { if (n > 0) { d = 1.0f / n; } return d; }',
    'float f(int n, float d) { if (d > 0) { do { d = 1.0f / d; } while (n--); } if (n > 0) { for (;;) { d = 1.0f / n; } } return d; }',
]
NUMERATOR_EDITS = [
    ("n > 0", "n < 0"), ("n > 0", "n > 1"), ("1.0f / d", "2.0f / d"), ("1.0f / d", "1.0 / d"), ("for (", "if ("), ("{ float r;", "{ float repair_one; float r;"), ("float f(", "float repair_one;\nfloat f("),
    ("1.0f / d", "1.0f/d"), ("1.0f / d", "1.0f / 2"), ("while (n--)", "n--;"), ("{ if (n", "{ n = 2; if (n"),
]
WORD = [
    'struct S { float a; int b; }; void f(struct S *p, float x, float y) { p->a = x * y; }',
    'void f(struct S *p, f32 x, f32 y) { p->a = x * y; }',
    'struct S { f32 a; }; void f(struct S *p, f32 x, f32 y) { p->a = x*y; }',
    'struct S { double a; float b; }; void f(struct S *p, float x, float y) { p->a = x * y; p->b = x * y; }',
]
WORD_EDITS = [
    ("float a;", "int a;"), ("float a;", "float c; float a;"), ("float a; int b;", "float a; int a;"), ("p->a = x * y", "p->a = x * 2"), ("p->a", "q->a"), ("struct S *p", "struct S *q"),
    ("struct S *p", "S *p"), ("float x", "int x"), ("float y", "double y"), ("struct S {", "struct T {"), ("{ p->a", "{ foo(); p->a"), ("repair_float_word", "repair_float_word2"),
    ("void f(", "int repair_float_word;\nvoid f("), ("float a;", "float\ta;"), ("struct S *p", "struct S *p, int z"),
]
SELECTOR = [
    'extern u8 tab[4]; void f(u16 *o, u16 v, int i) { u16 h; u8 b; u16 r; h = v; b = tab[i]; if (b) { r = h | 1; } else { r = h | 2; } *o = r; }',
    'extern unsigned char tab[]; void f(u16 *o, u16 *v) { u16 h; u8 b; u16 r; h = v->x; b = tab[3]; if (b) { r = h | 0x10; } else { r = h | 0x20; } *o = r; }',
    'extern u8 tab[4]; void f(u16 *o, u16 *v, int i) { u16 h, b, r; h = v[i]; b = tab[i]; if (b) { r = h | 1; } else { r = h | 2; } *o = r; }',
]
SELECTOR_EDITS = [
    ("tab[i]", "tab[h]"), ("h = v;", "h = b;"), ("if (b)", "if (h)"), ("r = h | 1", "r = b | 1"), ("else { r = h | 2; }", "else { q = h | 2; }"), ("extern u8", "extern volatile u8"), ("extern u8", "extern u16"),
    ("u16 h;", "u16 h; u8 *tab;"), ("*o = r;", "*o = r; use(&b);"), ("*o = r;", "*o = r; use(&h);"), ("u16 b;", "u16 h;"), ("u8 b;", "u8 r;"), ("tab[4]", "tab"), ("tab[4]", "tab[4][2]"),
    ("void f(", "#define h q\nvoid f("), ("h = v;", "{ h = v; }"), ("b = tab[i];", "b = tab[i]; "), ("else {", "else if (z) { r = 0; } else {"), ("tab[i]", "tab[ 2 ]"),
]
SELECTOR_HEADERS = ["", "", "", "#define b c", "#define foo 1", "extern volatile int w;", "typedef volatile int vi;"]
RECORD = [
    'extern struct R * volatile cur; struct R *f(int i) { struct R *base; base = cur; return base + i; }',
    'extern R * volatile cur; R *f(unsigned i) { R *base; R *out; base = cur; out = base + i; return out; }',
    'extern struct R * volatile cur; struct R *f(int i) { struct R *base; base = cur; return base + i; }',
]
RECORD_EDITS = [
    ("base = cur;", "base = other;"), ("int i", "float i"), ("int i", "int *i"), ("struct R *base;", "struct R *base; int cur2;"), ("struct R *base;", "int base;"), ("base + i", "base + 1"),
    ("return base", "return &base, base"), ("base = cur;", "use(&base); base = cur;"), ("* volatile", "* const"), ("* volatile", "volatile *"), ("extern struct", "static struct"),
    ("f(int i)", "f(unsigned i)"), ("f(int i)", "f(char i)"), ("struct R *base;", "struct R *base;\n"), ("R *base;", "R * base;"), ("{ struct R *base;", "{ int cur; struct R *base;"),
    ("extern", "#define cur c\nextern"), ("return base", "base2 = base; return base"),
]


def src_for(rng, seeds, edits, rounds=(0, 0, 0, 0, 1, 1, 2)):
    src = common.mutate(rng, rng.choice(seeds), edits, rounds=rounds)
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    return src


def int_set(rng, good):
    return rng.choice([set(good)] * 5 + [set(), {good[0] + 1}, set(good) | {99}, {-1}])


def make(fn, seeds, edits, evidence, headers=HEADERS, name="f"):
    def gen(rng):
        a = [src_for(rng, seeds, edits), name if rng.random() < .96 else "g", rng.choice(headers)]
        if evidence is not None:
            a.append(evidence(rng))
        return a
    return gen


_CASES = [
    ("offset_shift", make("offset_shift", OFFSET, OFFSET_EDITS, lambda r: int_set(r, [2, 3, 4]))),
    ("clamp_fallback", make("clamp_fallback", CLAMP, CLAMP_EDITS, lambda r: int_set(r, [1, 2, 0]))),
    ("shared_zero", make("shared_zero", SHARED, SHARED_EDITS, None)),
    ("float_store_boundary", make("float_store_boundary", STORE, STORE_EDITS, None)),
    ("signed_mask", make("signed_mask", MASK, MASK_EDITS, None, headers=MASK_HEADERS)),
    ("previous_record", make("previous_record", PREVIOUS, PREVIOUS_EDITS, lambda r: r.choice([{4}] * 4 + [set(), {0}, {1, 2}]))),
    ("numerator", make("numerator", NUMERATOR, NUMERATOR_EDITS, None)),
    ("float_word", make("float_word", WORD, WORD_EDITS, None)),
    ("selector", make("selector", SELECTOR, SELECTOR_EDITS, lambda r: r.choice([{"tab"}] * 6 + [{"other"}, {"tab", "other"}, set()]), headers=SELECTOR_HEADERS)),
    ("volatile_record", make("volatile_record", RECORD, RECORD_EDITS, lambda r: r.choice([{"cur"}] * 6 + [{"other"}, {"cur", "x"}, set()]), headers=SELECTOR_HEADERS)),
]


def wrap(fn):
    func = getattr(repairs, fn)
    if fn in ("shared_zero", "float_store_boundary", "signed_mask", "numerator", "float_word"):
        return lambda s, n, h: repairs.variants(s, n, h, [(func, ())])
    return lambda s, n, h, e: repairs.variants(s, n, h, [(func, (e,))])


FUNCTIONS = {f"target_schedule_repairs.{fn}": gen for fn, gen in _CASES}
WRAPPERS = {f"target_schedule_repairs.{fn}": wrap(fn) for fn, _ in _CASES}
