"""Generators for prelude_pointer_inline_repairs: m2c's first loads (`entry = ...; alias = entry; a = ...alias...`) then arms that reassign."""
from .common import mutate

SOURCE = '''void f(void *arg0, s32 mode)
{
    void *entry;
    void *alias;
    s32 a;
    s32 b;
    entry = *(void **)((char *)arg0 + 0x68);
    alias = (void *)entry;
    a = *(s8 *)((char *)alias + 0xE);
    b = *(s8 *)((char *)alias + 0x10);
    switch (mode)
    {
        case 0:
            alias = *(void **)((char *)arg0 + 0x68);
            use(alias, a, b);
            break;
    }
}
'''
EDITS = [("    alias = (void *)entry;\n", ""), ("    alias = (void *)entry;\n", "    alias = entry;\n"), ("alias = *(void **)((char *)arg0 + 0x68);\n            use(", "use("),
         ("    s32 b;\n", ""), ("    void *entry;\n", ""), ("    void *entry;\n", "    void *entry, *x;\n"), ("    a = *(s8 *)((char *)alias + 0xE);\n", "    a = g(alias);\n"),
         ("    a = *(s8 *)((char *)alias + 0xE);\n", "    a = 1;\n    entry = 3;\n"), ("    b = *(s8 *)((char *)alias + 0x10);\n", "    *(s8 *)alias = 1;\n"),
         ("    entry = *(void **)((char *)arg0 + 0x68);\n", "    entry = *(void **)((char *)arg0 + 0x68);\n    entry = entry;\n"), ("    switch (mode)", "    if (mode) { use(entry); }\n    switch (mode)"),
         ("    switch (mode)", "    mode++;\n    switch (mode)"), ("use(alias, a, b);", "use(alias, a, b, entry);"), ("    s32 a;\n", "    s32 a;\n    register s32 q;\n    q = a;\n"),
         ("    b = ", "    b = a + "), ("0x68", "0x\\68"), ("    alias = (void *)entry;\n", "    alias = (void *)entry; /* x */\n"), ("    entry = ", "    \n    entry = "),
         ("    entry = *(void **)((char *)arg0 + 0x68);\n", "    ;\n    entry = *(void **)((char *)arg0 + 0x68);\n"), ("    void *alias;\n", "    void *alias;\n    s32 cnt;\n    cnt = alias;\n"),
         ("    entry = ", "    cnt = 0;\n    entry = "), ("void f", "void h"), ("(void *)entry", "(void *)alias2"), ("            break;", "            return;"), ("    a = *(s8", "    a = (*(s8")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3)), "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"prelude_pointer_inline_repairs.variants": args}
