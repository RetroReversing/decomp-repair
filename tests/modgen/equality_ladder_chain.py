"""Generators for equality_ladder_chain: m2c's tree of `==`/`!=` tests on one parameter (shared blocks reached by forward gotos, a
`mode` local that only takes literals, negative and narrow locals, casts, an else-less ladder) with mutations that make it decline
(writes to the selector, loops, address-of, backward gotos, too few numbers)."""
from modgen.common import mutate

TREE = '''extern int gStep;
extern int gPage;

void pick(int kind) {
    int mode;

    mode = 1;
    if (kind == 1) {
        gPage = kind;
        gStep = 0;
        return;
    }
    if (kind != 2) {
        if (kind == 3) {
            /* Duplicate return node */
            gPage = kind;
            gStep = kind;
            return;
        }
        mode = 7;
        if (kind != 4) {
            if (kind == 5) {
                goto block_9;
            }
        } else {
            gPage = kind;
            gStep = kind;
        }
    } else {
block_9:
        gPage = kind;
        gStep = mode;
    }
}
'''
NONE = '''int f(int x) {
    if (x != 1) {
        if (x == 2) { return 20; }
        if (x != 3) { return -1; }
        return 30;
    }
    return 10;
}
'''
CASTS = '''void f(int x) {
    int v;
    v = -2;
    if (x == 1) { a = (u8) x; b = c-v; }
    if (x == 2) { a = v; }
    if (x == 3) { a = 0; }
}
'''
NARROW = '''void f(int x) {
    u8 v;
    v = 511;
    if (x == 1) { a = v; }
    if (x == 2) { a = 2; }
    if (x == 3) { a = 3; }
}
'''
LADDER = 'void f(int x) {\n    if (x == 1) { a = 1; } else if (x == 2) { a = 2; } else if (x == 3) { a = 3; } else if (x == 0x10) { a = x; }\n}\n'
SEEDS = [(TREE, "pick"), (TREE, "pick"), (NONE, "f"), (CASTS, "f"), (NARROW, "f"), (LADDER, "f")]
MUT = [("kind == 4", "kind == 4u"), ("kind != 4", "kind != -1"), ("mode = 7;", "mode = x;"), ("gStep = kind;", "kind = 4;"), ("gPage = kind;", "g(&kind);"), ("goto block_9;", "goto top;"),
       ("block_9:", "block_9: kind = kind;"), ("if (kind == 5) {", "while (kind) {"), ("mode = 1;", "mode = 1; mode++;"), ("int mode;", "u8 mode;"), ("int mode;", "short mode;"),
       ("mode = 7;", "mode = 300;"), ("mode = 1;", "mode = -1;"), ("return;", "return 1;"), ("x == 2", "x == 0xFFFFFFFF"), ("x == 1", "x == -1"), ("x == 3", "x == 1"),
       ("return 30;", "return mode;"), ("a = 2;", "a = x;"), ("a = v;", "a = (int) v;"), ("x == 1", "y == 1"), ("v = -2;", "v = 3;"), ("v = 511;", "v = 100;"), ("u8 v;", "int v;"),
       ("if (x == 3) { a = 0; }", "if (x == 3) { a = 0; } else { b = 1; }"), ("else if (x == 3)", "else if (x == 3 && x)"), ("{ a = 1; }", "{ a = 1; return; }"),
       ("a = 3;", "a = 3; return;"), ("void f(int x) {", "void f(int x) {\n    int t;\n    t = 5;"), ("a = 3;", "a = 3; b = t;"), ("int v;", "int v; int w;"), ("kind == 1", "kind == 1u")]


def args(rng):
    src, name = rng.choice(SEEDS)
    src = mutate(rng, src, MUT, rounds=(0, 0, 1, 1, 2))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, name if rng.random() < .97 else "other"]


FUNCTIONS = {"equality_ladder_chain.variants": args}
