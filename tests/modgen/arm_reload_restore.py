"""Generators for arm_reload_restore (tests/module_diff.py): the module's own test source (a format switch whose arm loads three
table entries, with a dead reload through an inline helper), with arms, helper shape, types, locals and breaks mutated."""
from . import common

SOURCE = '''
inline static int reload(u8 *table, u8 index)
{
    return table[index] & 0xFF;
}

void f(u8 *table, u8 *code, u8 *out, s32 kind)
{
    s32 a;
    s32 b;
    s32 c;
    u32 tmp;
    switch (kind) {
    case 3:
        tmp = table[code[1]];
        out[0] = tmp;
        c = table[code[2]];
        out[1] = (u8) c;
        tmp = table[code[3]];
        a = reload(table, code[1]);
        a = (u8) tmp;
        b = c & 0xFF;
        c = tmp & 0xFF;
        out[2] = tmp;
        out += 3;
        break;
    default:
        a = 0;
        break;
    }
    use(a, b, c);
}
'''

EDITS = [("        a = (u8) tmp;\n", "        b = 1;\n"), ("reload(table, code[1])", "reload(table, code[2])"), ("reload(table, code[1])", "reload(table,code[1])"),
         ("reload(table, code[1])", "other(table, code[1])"), ("return table[index] & 0xFF;", "return table[index] & 0xFE;"),
         ("return table[index] & 0xFF;", "return table[index] & 255;"), ("return table[index] & 0xFF;", "return index[table] & 0xff;"),
         ("(u8 *table, u8 index)", "(u8 *table)"), ("(u8 *table, u8 index)", "(u8 *index, u8 table)"), ("(u8 *table, u8 index)", "(u8 table[], u8 index)"),
         ("u8 *table", "s32 *table"), ("u8 *table", "unsigned char *table"), ("u8 *table, u8 *code", "const u8 *table, u8 *code"),
         ("        break;\n    default", "    default"), ("    case 3:", "    case 3: case 4:"), ("        out += 3;\n", "        if (a) b = 2;\n"),
         ("        out[2] = tmp;\n", "        out[2] = tmp; { }\n"), ("        c = table[code[2]];", "        c = table[code[2]] + 1;"),
         ("        tmp = table[code[3]];", "        tmp = table[code[3]];\n        tmp = table[code[4]];"),
         ("        tmp = table[code[1]];", "        tmp = table[code[0]];"), ("    u32 tmp;\n", "    u32 tmp;\n    s32 first;\n"),
         ("    u32 tmp;\n", "    u32 tmp;\n    s32 first, first_1;\n"), ("        out[0] = tmp;", "        out[0] = tmp; c = c;"),
         ("    default:\n        a = 0;", "    case 5:\n        tmp = table[code[1]];\n        c = table[code[2]];\n        tmp = table[code[3]];\n        a = reload(table, code[1]);\n        a = tmp;\n        break;\n    default:\n        a = 0;"),
         ("        a = reload(table, code[1]);\n", "        a = reload(table, code[1]); \n"), ("a = reload", "a = ( reload"), ("kind) {", "kind) { if (kind) { }"),
         ("        tmp = table[code[1]];\n", "\n        tmp = table[code[1]];\n"), ("        out += 3;\n", "        out += 3; /* x */\n")]


def variants(rng):
    src = SOURCE if rng.random() < .95 else common.c_text(rng, 12)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, "f" if rng.random() < .97 else "g"]


FUNCTIONS = {"arm_reload_restore.variants": variants}
