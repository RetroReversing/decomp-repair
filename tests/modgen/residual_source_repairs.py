"""Generators for residual_source_repairs (tests/module_diff.py): one base source per repair (from the module's own tests), mutated."""
from . import common

NAMES = ["f", "func_8000C000", "run"]

ADDRESS = ('/* é */\nextern int tbl[]; extern int base;\nint f(int x) { u8 idx; u16 k; int y; idx = x; k = x + 1; '
           'y = *(base + (idx * 4)) + *(tbl + (k * 2)) + *(base + (x * 8)); return y + *(tbl + (idx * 8)); }\n')
ZERO = 'int f(int i) { int v; if (i != 26) { return 0; } v = i < 30; tail: return v ? 1 : 0; }'
CALL = ('extern unsigned char data[]; short *lookup(int); void consume(char *, short *);\n'
        'void f(char *out) { consume(out, lookup(data[0])); consume(out, lookup(3)); }')
ENTRY = 'int f(char *state, int *a, int *b) { char *p; int x; p = *state; x = p[0]; return x + *a + *b; }'
FRAME = ('extern int table; int run(int); void f(int i) { int off; int idx; int *p; '
         'idx = i; off = idx * 4; p = (int *)((char *)&table + off); *p = run(1); }')
BUFFER = 'extern int buffer; void f(int x) { format((char *)&buffer, x); notify(x, x, &buffer, 0); }'
DUP = ('void f(int arg) { int x; int y; if (arg < 0) { return; } '
       'else { x = 4; y = get(x); do { sink(y); } while (0); } }')
FWD = 'float dist(void *); float f(char *s, float *p) { return dist(s + 4); }'

EDITS = {
    "address_order": [("u8 idx;", "u16 idx;"), ("u8 idx;", "int idx;"), ("* 4)", "* 8)"), ("* 4)", "* 3)"), ("(base +", "(idx +"), ("x = ", "/* c */ x = "),
                      ("int y;", "int y;\n#define u8 int"), ("return y", "// c\n return y"), ("extern int base;", "extern int base, idx;"), ("idx = x;", "")],
    "zero_exit": [("int v;", "extern int v;"), ("int v;", "int v; int w;"), ("i != 26", "i != 0x1A"), ("i != 26", "i != 026"), ("v = i < 30;", "v = i < 30 && i;"),
                  ("v ? 1 : 0", "(v) ? (1) : (0)"), ("v ? 1 : 0", "v"), ("tail:", "tail :"), ("{ return 0; }", "{ return 1; }"), ("return v", "return &v"),
                  ("int v;", "static int v;"), ("int v;", "unsigned v;"), ("int v;", "volatile int v;"), ("f(int i)", "f(int i, int j)"), ("return 0;", "return 0 ;")],
    "call_lifetimes": [("consume(out,", "consume(next(out),"), ("lookup(data[0])", "lookup(data[0], 1)"), ("short *lookup", "short lookup"), ("short *lookup", "int *lookup"),
                       ("char *out", "char *out, int z"), ("consume(out, lookup(3));", "consume(out, 3, lookup(3));"), ("extern unsigned char data[];", "unsigned char *data;"),
                       ("consume(out,", "consume(&out,"), ("consume(out,", "consume(lookup(data[0]),"), ("void f(", "volatile int q; void f("),
                       ("lookup(data[0])", "lookup(out)"), ("consume(out,", "consume(data,"), ("consume(out,", "consume(5,"), ("lookup(3)", "lookup(3) + 1")],
    "entry_lifetimes": [("return x", "a++; return x"), ("return x", "return x + *a"), ("int *a, int *b", "int *a, int *b, int *c"), ("char *state,", ""), ("p = *state;", "p = *state; q = 1;"),
                        ("x = p[0];", "x = p[0]; b = 0;"), ("x = p[0];", "x = p[0]; *a = 1;"), ("x = p[0];", "x = p[0]; y = &a;"), ("int *a", "int a"), ("int *a", "int * a"),
                        ("p = *state;", "x = 1; p = *state;"), ("char *p;", "char *p; int *r;"), ("*b", "b[1]"), ("return x + *a + *b;", "return x + *a + *b + *a;"),
                        ("int *a, int *b", "int *b, int *a"), ("int *a, int *b", "int *b2, int *a2")],
    "frame_address": [("*p = run", "off++; *p = run"), ("*p = run", "*p = 3; *p = run"), ("idx = i;", "idx = i; i++;"), ("off = idx * 4;", "off = idx * 4; off += 1;"), ("off = idx * 4;", "off = i * 4;"),
                      ("(int *)((char *)&table + off)", "(int *)((u8 *)&table + off)"), ("(int *)((char *)&table + off)", "(int *)((char *)&table + idx)"), ("int run(int);", "void run(int);"),
                      ("int run(int);", ""), ("int *p;", "int *p; int *q;"), ("int off;", "static int off;"), ("idx * 4", "idx * 0x4"), ("idx * 4", "idx * 4U"), ("&table", "&table2"),
                      ("*p = run(1);", "*p = run(1, 2);"), ("*p = run(1);", "*p = run(1); use(p);"), ("off = idx", "idx2 = idx; off = idx"), ("int idx;", "int idx; int z;"),
                      ("int idx;", "extern int idx;")],
    "buffer_preparation": [("format(", "notify("), ("extern int buffer;", ""), ("extern int buffer;", "extern int buffer, other;"), ("&buffer, 0", "&buffer2, 0"), ("notify(x, x,", "notify(x,"),
                           ("notify(x, x, &buffer, 0);", "notify(x, x, &buffer);"), ("(char *)&buffer", "(unsigned char *)&buffer"), ("(char *)&buffer", "(char *) & buffer"),
                           ("void f(", "int buffer2; void f("), ("void f(int x) {", "void f(int x) { int buffer;"), ("format(", "{ format("), ("; notify", "; use(); notify"),
                           ("notify(x, x, &buffer, 0);", "notify(x, x, &buffer, 0); format((char *)&buffer, x); notify(x, y, &buffer, 1);")],
    "duplicate_call_setup": [("if (arg < 0)", "if ((arg = -1) < 0)"), ("int arg", "char arg"), ("int arg", "unsigned int arg"), ("int arg", "int arg, int other"), ("x = 4;", "x = 4; z = 5;"),
                             ("y = get(x);", "y = x;"), ("y = get(x);", "y = get(x); w = h(y); v = k(w);"), ("do {", "while (1) {"), ("sink(y);", "arg++;"), ("sink(y);", "&arg;"),
                             ("int x;", "int x; int arg2;"), ("else {", "else { a = 1; b = 2; c = 3; d = 4; e = 5; g = h(1);"), ("int x;", "int arg;"), ("x = 4;", "x == 4;")],
    "forward_second_pointer": [("float dist(void *);", "float dist(void *, float *);"), ("float dist(void *);", "double dist(void *);"), ("float dist(void *);", "f32 dist(void *p);"),
                               ("float *p", "float p"), ("float *p", "float *p, int q"), ("char *s, float *p", "float *p"), ("dist(s + 4)", "dist(s + 4, 1)"), ("dist(s + 4)", "dist(s) + dist(s)"),
                               ("dist(s + 4)", "dist (s + 4)"), ("float f(", "int g; float f("), ("char *s,", "char *s ,"), ("void *);", "void *); float dist2(void *);")],
}
BASES = {"address_order": ADDRESS, "zero_exit": ZERO, "call_lifetimes": CALL, "entry_lifetimes": ENTRY, "frame_address": FRAME,
         "buffer_preparation": BUFFER, "duplicate_call_setup": DUP, "forward_second_pointer": FWD}
HEADERS = ["", "", "", "", "", "#define idx 1", "extern short *lookup(int);", "float dist(void *);", "#define tail 2", "extern int buffer;", "char *state;", "#define v 1"]


def make(function):
    def args(rng):
        name = rng.choice(NAMES)
        if rng.random() < 0.03:
            out = [common.c_text(rng, 20), name, ""]
        else:
            src = common.mutate(rng, BASES[function], EDITS[function], rounds=(0, 0, 0, 1, 1, 2, 3))
            if rng.random() < 0.15:
                src = "typedef unsigned char u8;\n" + src
            fn = name if rng.random() < 0.95 else "other"
            import re as _re
            src = _re.sub(r"\bf\b(?=\()", fn, src) if fn != "f" else src
            out = [src, name, rng.choice(HEADERS) if rng.random() < 0.3 else ""]
        if function == "forward_second_pointer":
            out.append(rng.choice(["dist", "dist", "dist", "other", "9bad", "d.st"]))
        return out
    return args


FUNCTIONS = {f"residual_source_repairs.{fn}": make(fn) for fn in BASES}
