"""Generators for pointer_reload_web_split (tests/module_diff.py): a pointer local reloaded from a global several times."""
from modgen.common import mutate

SOURCE = '''extern u8 * volatile gState;
void reset(void)
{
    u8 *p;
    u8 *q;
    if ((p = gState) != NULL)
    {
        p[7] = 0;
        p = gState;
        p[0x2F] = 0;
        q = gState;
        *((s32 *) (p + 0x20)) = 0;
        q[0x28] = 0;
        p = gState;
        *((s32 *) q) = 0;
        p[0x29] = 0;
        q = gState;
        q[0x2D] = 0;
    }
}
'''

SECOND = '''void other(u8 *arg)
{
    u8 *t;
    u8 *u;
    t = gState;
    t[1] = 1;
    t = gState;
    t[2] = 2;
    u = arg;
    u[3] = 3;
    u = gState;
    u[4] = 4;
    t = u;
}
'''

EDITS = [("    if ((p = gState) != NULL)", "    while (gFlag)\n    if ((p = gState) != NULL)"), ("        q[0x2D] = 0;\n    }\n", "        q[0x2D] = 0;\n    }\n    g(q);\n"),
         ("        p[0x2F] = 0;", "        lab:\n        p[0x2F] = 0;"), ("void reset(void)", "void reset(u8 *p)"), ("        p[7] = 0;", "        g(&p);"),
         ("        p = gState;\n        p[0x2F]", "        p = gState + p;\n        p[0x2F]"), ("        q = gState;\n        q[0x2D]", "        goto lab;\n        q = gState;\n        q[0x2D]"),
         ("    if ((p = gState) != NULL)\n    {", "    switch (gFlag) {\n    case 1:\n    {"), ("    {\n        p[7]", "    {\n        for (;;) {\n        p = gState;\n        }\n        p[7]"),
         ("    u8 *q;\n", "    u8 *q;\n    int z;\n"), ("u8 *p;", "struct S *p;"), ("u8 *p;", "unsigned char **p;"), ("    if ((p = gState) != NULL)", "    do { p = gState; } while (0);\n    if ((p = gState) != NULL)"),
         ("        q[0x28] = 0;", "        q[0x28] = 0;\n        if (q) { p = gState; p[1] = 1; }"), ("        q = gState;\n        q[0x2D] = 0;", "        q = gState;"),
         ("reset", "other")]
EDITS2 = [("    t = u;\n", "    return t;\n"), ("    t = gState;\n    t[1] = 1;\n", "    t[1] = 1;\n"), ("    u = arg;\n", "    u = gState;\n"), ("    t[2] = 2;", "    t[2] = t;"),
          ("    u = gState;\n    u[4] = 4;", "    {\n    u = gState;\n    u[4] = 4;\n    }"), ("void other(u8 *arg)\n{", "void other(u8 *arg)\n{\nagain:"), ("u8 *u;", "u8 *u, *w;"),
          ("    t = u;\n", "    if (arg) goto again;\n"), ("    t = u;\n", "    while (t) { t = gState; t[0] = 0; }\n")]


def args(rng):
    if rng.random() < .65:
        return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2)), rng.choice(["reset"] * 15 + ["nope"])]
    return [mutate(rng, SECOND, EDITS2, (0, 1, 1, 2)), rng.choice(["other"] * 15 + ["nope"])]


FUNCTIONS = {"pointer_reload_web_split.variants": args}
