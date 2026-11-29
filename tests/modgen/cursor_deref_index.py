"""Generators for cursor_deref_index (tests/module_diff.py): the docstring's table walk, with random perturbations at each gate."""
from modgen.common import mutate

BASE = """void fn(s32 count, void *a0) {
    void **p;
    char *t4;
    s32 *t5;
    s32 i;
    t4 = ((char *) &flags) - 1;
    t5 = (s32 *) &other;
    p = (void **) (((char *) &table4) - 0x10);
    i = 0;
    do {
        if (*p == NULL) { make(i); use(*p); t4[0] &= ~(1 << i); t4[-1] &= ~(1 << i); }
        r = *t5;
        i += 1;
        p += 1;
    } while (count > i);
    p = NULL;
}
"""

EDITS = [
    ("count > i", "i < count"), ("count > i", "i > count"), ("count > i", "count > i + 1"), ("i += 1;", "i++;"), ("p += 1;", "++p;"),
    ("p += 1;", "p++;"), ("i = 0;", "i = 1;"), ("i = 0;", ""), ("*p == NULL", "p[0] == NULL"), ("*p == NULL", "p[2] == NULL"),
    ("use(*p)", "use(p)"), ("use(*p)", "use(p[1])"), ("use(*p)", "use(*(s32 *) p)"), ("make(i)", "g(p, i)"), ("make(i);", "break;"),
    ("r = *t5;", "return;"), ("r = *t5;", "r = t4[1];"), ("p = (void **) (((char *) &table4) - 0x10);", "p = table;"),
    ("p = (void **) (((char *) &table4) - 0x10);", ""), ("t4 = ((char *) &flags) - 1;", "t4 = foo(1);"), ("t5 = (s32 *) &other;", "t5 = (s32 *) (&other);"),
    ("t5 = (s32 *) &other;", "t5 = (s32 *) &other; t5 = 0;"), ("    p = NULL;\n", "    use(p);\n"), ("    p = NULL;\n", ""),
    ("        i += 1;\n        p += 1;", "        p += 1;\n        i += 1;"), ("        i += 1;", "        i += 1; i += 1;"),
    ("do {", "asm(\"\"); do {"), ("        r = *t5;\n", "        if (c) { i += 1; }\n"), ("s32 *t5;", "s32 *t5; s32 r;"),
    ("t4[0]", "(*(char **) t5)[0]"), ("p = (void **)", "g(&p); p = (void **)"), ("*p == NULL", "(void *) *p == NULL"), ("*p == NULL", "(s32) *p == NULL"),
]


def args(rng):
    src = mutate(rng, BASE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .5:
        src = src.replace("r = *t5;", "r = *t5;")
    return [src, rng.choice(["fn"] * 25 + ["x"]), rng.choice(["", "s32 table4;\n"])]


FUNCTIONS = {"cursor_deref_index.variants": args}
