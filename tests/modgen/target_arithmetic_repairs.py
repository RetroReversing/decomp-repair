"""Generators for target_arithmetic_repairs: each repair gets C sources shaped as the repair's own pattern describes (a do/while counter reset after
the loop, a signed 32x32 high word, a float sum of three to five terms, a packed field opcode staged in a mask, a top-tested byte trim loop),
mutated so each branch (scope, types, aliasing, labels, evidence mismatches) is reached. Functions take the Python signatures directly."""
from decomprepair import target_arithmetic_repairs as repairs

from . import common

HEADERS = ["", "", "", "", "struct S { float x; float y; float z; };", "#define X 1", "extern int g;", "#define i j", "extern volatile int v;", "float sqrtf(float);",
           "float sqrtf(float x);", "float sqrtf(double);", "#define M2C_FIELD(p, t, off) (*(t)((s8 *)(p) + (off)))",
           "float sqrtf(float);\nstruct S { float x; float y; float z; };", "float sqrtf(float);\ndouble sqrt(double);\nstruct S { float x; float y; float z; };",
           "struct S { float x; float y; float z; };", "struct S { float x; float y; float z; };"]

RESET = [
    'void f(void) { int i; int j; i = 0; do { use(i); i++; } while (i < 8); j = 0; step(); }',
    'void f(void) { int i; i = 0; do { use(i); i += 1; } while (i < 8); i = 0; step(); }',
    'void f(int n) { unsigned i; u32 j; i = 0; do { use(i); ++i; i++; } while (i < 0x10); j = 0u; step(1); }',
]
RESET_EDITS = [
    ("i < 8", "i < 9"), ("i < 8", "i <= 8"), ("i < 8", "j < 8"), ("step()", "other()"), ("j = 0;", "j = 1;"), ("j = 0;", "k = 0;"), ("use(i);", "break;"), ("use(i);", "continue;"), ("use(i);", "return;"),
    ("use(i);", "goto out;"), ("use(i);", "x: use(i);"), ("use(i);", "use(j);"), ("use(i);", "use(&i);"), ("i++;", "i--;"), ("i++;", ""), ("int i;", "float i;"), ("int i;", "int *i;"), ("int i;", "volatile int i;"),
    ("do {", "{ do {"), ("} while", "} while"), ("while (i < 8);", "while (i < 8) ;"), ("int j;", "int j; int j;"), ("void f(void) {", "int i; void f(void) {"), ("{ int", "{ { int"), ("i = 0;", "i = 0; j = 0;"),
    ("step();", "step(); j = 2;"), ("j = 0; step();", "j = 0; ; step();"), ("while (i < 8); j", "while (i < 8); j"), ("i += 1;", "i += 2;"),
]
HIGH = [
    'int f(int a, int b) { int h; h = (((long long)a * b) >> 32); return h; }',
    'int f(int a) { return (((s64)a * 3) >> 32); }',
    'int f(s32 a, s32 b) { s32 h; h = (int)(((long long)a * 0x7fffffff) >> 32); return h; }',
    'int f(int a, int b) { return (int)(((signed long long)a * b) >> 32U); }',
]
HIGH_EDITS = [
    ("int a", "unsigned a"), ("int a", "float a"), ("int b", "unsigned b"), ("int h;", "unsigned h;"), ("int h;", "int *h;"), ("long long", "int"), ("long long", "unsigned long long"), ("* b)", "* c)"), ("* b)", "* 5)"),
    ("* 3)", "* 3u)"), ("* 3)", "* 3L)"), ("* 3)", "* 0x80000000)"), ("* 3)", "* 3000000000)"), ("* 0x7fffffff", "* 0x7FFFFFFFu"), (">> 32", ">> 31"), (">> 32", ">> 33"), ("h = (", "h += ("),
    ("; return h;", " ; g(h); return h;"), ("h = (", "x = ("), ("return (", "return 1 + ("), ("return (((", "return ((("), ("(int)(", "(unsigned)("), ("int f(", "static int f("), ("int f(", "inline int f("),
    ("int f(", "unsigned f("), ("int f(", "void f("), ("int f(", "static inline int f("), ("; }", ";; }"), ("{ int h;", "{ int repair_product; int h;"), ("int f(", "int repair_product; int f("),
    ("(((", "( (("), (">> 32)", ">> 32) + 1)"),
]
FLOATS = [
    'float f(float a, float b, float c) { float s; s = a + b + c; return s; }',
    'float f(float a, float b, float c, float d) { float s; s = a + b * c + d + a; return s * a; }',
    'double f(double a, double b, double c) { double s; s = sqrt(a + b + c); return s; }',
    'float f(float a, float b, float c) { float s; s = sqrtf(a + b + c); return s / b; }',
    'float f(struct S *p, float a) { float s = p->x + p->y + p->z; return s * a; }',
    'float f(struct S *p, float a) { float s; s = p->x + p->y + a; return s; }',
]
FLOATS_EDITS = [
    ("a + b + c", "a + b"), ("a + b + c", "a + b + c + d + a + b"), ("a + b + c", "a + b + 1.0f"), ("a + b + c", "a + b + s"), ("a + b + c", "a + b + g(c)"), ("a + b + c", "a + (b + c) + c"),
    ("float b", "int b"), ("float s;", "double s;"), ("float s;", "float *s;"), ("float s;", "volatile float s;"), ("float s;", "float s; float t;"), ("float a,", "double a,"), ("s = ", "s += "), ("s = ", "t = "),
    ("s = ", "x = s = "), ("; return s", "; g(&s); return s"), ("return s * a", "return s * c"), ("return s * a", "return s - a"), ("return s / b", "return s / b + 1"), ("float f(", "static float f("),
    ("float f(", "double f("), ("sqrtf(", "other("), ("float s;", "float s; s = 1;"), ("p->z", "p->w"), ("p->z", "q->z"), ("struct S *p", "struct T *p"), ("float s = p->x", "float s = p->x * a"),
    ("float f(", "float repair; float f("), ("float s = ", "float s; s = "), ("s = sqrt(", "s = (double)("), ("a + b * c + d + a", "a + b * c"), ("a + b * c + d + a", "a * b + c * d + a"),
    ("{ float s;", "{ { float s;"), ("a + b + c;", "a + b + c; s = s;"), ("return s;", "return s; }"),
]
OPCODE = [
    'void f(int x, int y) { int w; w = x & 0xF0; y = x | (w | 0x5); }',
    'void f(unsigned x, unsigned y) { unsigned w; w = (x >> 4) & 255; y = x | (w | 0x10U); use(y); }',
    'void f(int x, int y) { int w; use(1); w = x & 0xF0; g(); y = x | (w | 5); }',
]
OPCODE_EDITS = [
    ("0xF0", "0xF1"), ("0x5", "0x6"), ("| 5", "| 6"), ("x | (", "y | ("), ("x | (w", "x | (x"), ("int w;", "float w;"), ("int w;", "int *w;"), ("int w;", "volatile int w;"), ("w = x", "w += x"), ("w = x", "z = x"),
    ("w = x & 0xF0;", "w = x & 0xF0; w = x & 0xF0;"), ("y = x", "y = w; y = x"), ("g();", "w = 1;"), ("g();", "{ g(); }"), ("g();", "x: g();"), ("g();", "goto l;"), ("use(1);", "use(&w);"),
    ("use(y);", "use(w);"), ("{ int w;", "{ { int w;"), ("& 0xF0;", "& 0xF0 );"), ("& 0xF0;", "& (0xF0);"), ("& 0xF0;", "& 0xF0 + 1;"), ("& 255", "& 0xFF"), ("& 255", "255 &"), ("void f(", "int w; void f("),
    ("(w | 0x5)", "(w | 0x5U)"), ("(w | 0x5)", "(w | 0x05)"), ("(w | 0x5)", "(w)"), ("w = ", "w = (int)("),
]
TRIM_BODY = """void f(u8 *src, int count) {
  int seed;
  int low;
  u8 *ptr;
  seed = count & 0xFF;
  low = count & 0xFF;
  if (seed != 0) {
    ptr = low + src;
    for (;;) {
      low = count & 0xFF;
      if (*(u8 *)(ptr - 1) == 32) {
        count -= 1;
        low = count & 0xFF;
        ptr = low + src;
        if (low == 0) {
          low = count & 0xFF;
        } else {
          continue;
        }
      }
      break;
    }
  }
}
"""
TRIM = [TRIM_BODY, TRIM_BODY.replace("*(u8 *)(ptr - 1)", "M2C_FIELD(ptr, u8 *, -1)"), TRIM_BODY.replace("0xFF", "255").replace("*(u8 *)(ptr - 1)", "*(signed char *)(ptr - 1)")]
TRIM_EDITS = [
    ("== 32", "== 33"), ("== 32", "== 0x20"), ("== 32", "== 32u"), ("int count", "unsigned count"), ("int count", "float count"), ("int seed;", "float seed;"), ("int seed;", "volatile int seed;"), ("int low;", "int *low;"),
    ("u8 *ptr;", "u8 *ptr; u8 *q;"), ("ptr = low + src;\n    for", "ptr = low + src;\n    g(ptr);\n    for"), ("(ptr - 1)", "(ptr - 2)"), ("(u8 *)", "(u16 *)"), ("(u8 *)", "(char *)"), ("(u8 *)", "(unsigned char *)"),
    ("count -= 1;", "count -= 2;"), ("count -= 1;", "count--;"), ("continue;", "break;"), ("seed != 0", "seed == 0"), ("seed != 0", "seed"), ("  seed = count & 0xFF;\n", ""), ("  seed = count & 0xFF;\n", "  seed = count & 0xFF; count = 1;\n"),
    ("  seed = count & 0xFF;\n", "  seed = count & 0xFF;\n  if (x) {\n  }\n"), ("  low = count & 0xFF;\n  if (seed", "  low = 0;\n  if (seed"), ("low == 0", "low != 0"), ("  int seed;\n", "  int seed;\n  int count2;\n"),
    ("void f(", "int ptr; void f("), ("break;\n    }", "break;\n    }\n    g(ptr);"), ("u8 *src", "u8 *src, int *z"), ("&", "&"), ("low = count & 0xFF;\n      if", "low = count & 0xFF;\n      x: if"),
    ("src", "count"), ("ptr = low + src", "ptr = low + src + 1"), ("void f(", "volatile int hh; void f("), ("  int seed;", "  int seed = 0;"), ("g(", "g("),
]


def src_for(rng, seeds, edits, rounds=(0, 0, 0, 0, 1, 1, 2)):
    src = common.mutate(rng, rng.choice(seeds), edits, rounds=rounds)
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    return src


def make(seeds, edits, *evidence, headers=HEADERS):
    def gen(rng):
        a = [src_for(rng, seeds, edits), "f" if rng.random() < .96 else "g", rng.choice(headers)]
        for e in evidence:
            a.append(e(rng))
        return a
    return gen


_CASES = [
    ("exit_reset", make(RESET, RESET_EDITS, lambda r: r.choice([{8}] * 6 + [set(), {9}, {0x10}, {8, 16}, {-1}]), lambda r: r.choice([{"step"}] * 6 + [set(), {"other"}, {"step", "other"}]))),
    ("multiply_high", make(HIGH, HIGH_EDITS)),
    ("float_accumulator", make(FLOATS, FLOATS_EDITS, lambda r: r.choice([{"s", "d"}] * 6 + [{"s"}, {"d"}, set()]))),
    ("packed_opcode", make(OPCODE, OPCODE_EDITS, lambda r: r.choice([[(5, 0xF0), (0x10, 255)]] * 6 + [[], [(5, 0xF1)], [(0x10, 255)], [(6, 0xF0)], [(5, 0xF0)]]))),
    ("top_tested_trim", make(TRIM, TRIM_EDITS, lambda r: r.choice([{32}] * 6 + [set(), {33}, {0}, {32, 0}]))),
]


FUNCTIONS = {f"target_arithmetic_repairs.{fn}": gen for fn, gen in _CASES}
