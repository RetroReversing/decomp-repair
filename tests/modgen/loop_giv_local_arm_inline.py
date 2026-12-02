"""Generators for loop_giv_local_arm_inline (tests/module_diff.py): a table walk with pointer locals set at the top of a loop body."""
from .common import mutate

SOURCE = '''typedef unsigned short u16;
typedef int s32;
typedef struct { u16 used; char name[17]; char code[5]; } Entry;
typedef struct { s32 clear; char text[28]; } Raw;
extern Entry gEntries[];
extern Raw gRaw[];
extern s32 gResult;
extern s32 wait(void);
extern void submit(s32, s32, Raw *);
extern void decode(char *, char *, s32);

void scan(void)
{
    char *name;
    char *code;
    s32 i;
    s32 j;
    i = 0;
    do
    {
        name = gEntries[i].name;
        code = gEntries[i].code;
        submit(5, i, &gRaw[i]);
        if (wait() == 5)
        {
            gEntries[i].used = 0;
            j = 15;
            do { name[j] = 32; } while (--j >= 0);
            name[16] = 0;
            j = 3;
            do { code[j] = 32; } while (--j >= 0);
            code[4] = 0;
            gRaw[i].clear = 0;
            gResult = 0;
        }
        else
        {
            gEntries[i].used = 1;
            decode(name, gRaw[i].text, 16);
            decode(code, gRaw[i].text, 4);
        }
        i++;
    }
    while (i < 16);
}
'''

EDITS = [("decode(code, gRaw[i].text, 4);", "decode(name, gRaw[i].text, 4);"), ("do { code[j] = 32; } while (--j >= 0);", "j = 0;"),
         ("            code[4] = 0;\n", ""), ("        i++;\n", "        i += 1;\n"), ("        i++;\n", ""), ("code = gEntries[i].code;", "code = gEntries[j].code;"),
         ("code = gEntries[i].code;", "code = foo(i);"), ("    char *code;\n", ""), ("    char *name;\n", "    char *name;\n    s32 name_1;\n"),
         ("        if (wait() == 5)", "        if (0)"), ("        if (wait() == 5)", "        while (wait())"), ("do\n    {", "while (1)\n    {"),
         ("name = gEntries[i].name;", "name = &gEntries[i].name[0];"), ("name = gEntries[i].name;", "name = gEntries[i].name + i;"),
         ("submit(5, i, &gRaw[i]);", "submit(5, i, &name);"), ("name[16] = 0;", "name[0x10] = 0;"), ("name[16] = 0;", "name[i] = 0;"),
         ("    s32 j;\n", "    volatile s32 j;\n"), ("code = gEntries[i].code;", "code = gEntries[i].code, i = 3;"), ("gResult = 0;", "code = 0;"),
         ("name[16] = 0;", "name[16] = 0; name[15] = 1;"), ("gEntries[i].used = 0;", "gEntries[i].used = name[0];"),
         ("            gEntries[i].used = 1;\n", "            gEntries[i].used = 1; name[2] = 1;\n"), ("    char *name;", "    unsigned char *name;"), ("    char *code;", "    char **code;")]


def variants(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2, 3))
    return [src, "scan" if rng.random() < .96 else "nothere"]


FUNCTIONS = {"loop_giv_local_arm_inline.variants": variants}
