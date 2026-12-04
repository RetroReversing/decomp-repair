"""Generators for observed_flow_repairs (tests/module_diff.py): the staged first read, sentinel loop and guarded initializer sources of tests/test_observed_repairs.py."""

FIRST = 'void f(void) { int **p; int *q; p = A; q = B; if (*p) call(q); }'
FIRST_EDITS = [("q = B;", "q = get();"), ("if (*p)", "if (*p == mutate())"), ("if (*p)", "if (*p != NULL)"), ("if (*p)", "if (*p == 0)"), ("if (*p)", "if (*q)"),
               ("p = A;", "p = &A;"), ("q = B;", "q = &B;"), ("int *q;", "int q;"), ("int **p;", "int *p;"), ("q = B;", "p = B;"), ("{ int", "{ goto l; int"),
               ("void f", "int f"), ("int **p;", "struct S **p;"), ("p = A;", "p == A;"), ("if (*p)", "if ( * p ) "), ("p = A;", "if (c) { p = A; }")]
FIRST_HEADERS = ["", "", "#define UNUSED 7", "#define A get()", "#define NULL ((void *)0)", "volatile int v;", "#include <x>"]
SENT = ('void f(void) { u16 s; u16 *p; p = A; s = *p; if (s != 65535) {'
        ' do { use(s); p++; s = *p; } while (s != 65535); } }')
SENT_EDITS = [("use(s);", "if (c) continue; use(s);"), ("65535", "32767"), ("while (s != 65535)", "while (s != 0xffff)"), ("s != 65535) {", "s != 65535) { x:"),
              ("u16 *p;", "u16 q;"), ("p++; s = *p;", "p++; s = *q;"), ("do {", "do { switch (s) {} "), ("} while", "} else {} while"), ("while (s != 65535); }", "while (s != 65535); } else { z(); }"),
              ("s = *p; if", "s = *p ; if"), ("u16 s;", "u16 s; u16 *s2;"), ("use(s);", "g(&s);"), ("void f", "int f"), ("p = A;", "p = A; s = 1;")]
GUARD = 'void f(int a) { int n; if (a) { n = 0; while (n<a) n++; } }'
GUARD_EDITS = [("if (a)", "if (a && n)"), ("if (a)", "save(&n); if (a)"), ("n = 0;", "n = 1;"), ("while (n<a) n++;", "for (;n<a;) n++;"), ("while (n<a) n++;", "do n++; while (n<a);"),
               ("while (n<a) n++;", "n++;"), ("int n;", "int n = 0;"), ("int n;", "char n;"), ("{ n = 0;", "{ n = 0 ;"), ("{ n = 0;", "{ m = 0;"), ("if (a)", "if (a) { x(); } if (a)"),
               ("int n;", "int n; { int n; }"), ("if (a) {", "if (a) { int q;"), ("n<a) n++;", "n<a) n++; n = 2;"), ("void f", "int f"), ("a) { int n;", "a) { int n; n = 5;")]


def pick(rng, src, edits, rounds=(0, 0, 1, 1, 2)):
    for _ in range(rng.choice(rounds)):
        old, new = rng.choice(edits)
        src = src.replace(old, new, 1)
    return src


def first_args(rng):
    return [pick(rng, FIRST, FIRST_EDITS), rng.choice(["f"] * 14 + ["g"]), rng.choice(FIRST_HEADERS)]


def sentinel_args(rng):
    return [pick(rng, SENT, SENT_EDITS), rng.choice(["f"] * 14 + ["g"]), rng.choice(FIRST_HEADERS[:3]), sorted(rng.sample([65535, 32767, 0, 65535, 1], rng.randint(0, 3)))]


def guard_args(rng):
    return [pick(rng, GUARD, GUARD_EDITS), rng.choice(["f"] * 14 + ["g"]), rng.choice(FIRST_HEADERS[:3]), sorted(set(rng.sample([0, 1, 0, 2], rng.randint(0, 2))))]


FUNCTIONS = {"observed_flow_repairs.first_read": first_args, "observed_flow_repairs.sentinel_loop": sentinel_args, "observed_flow_repairs.guarded_initializer": guard_args}
