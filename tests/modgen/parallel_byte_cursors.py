"""Generators for parallel_byte_cursors: the two shapes of the module's tests (a do-loop reading `*(u8 *)((char *)(lead) + k)` beside a
walking base, and an indexed `anchor[index * stride - k]` loop) with random strides, offsets, decoys and mutations."""
from modgen.common import mutate

CURSOR = """
void scan(u8 *records, int n) {
    u8 *base;
    void *lead;
    int i;
    base = records;
    i = 0;
    lead = base + OFF;
    do {
        consume(*base, *(u8 *)((char *)(lead) + -1), *(u8 *)((char *)(lead) + 0));
        lead += STR;
        i += 1;
        base += STR;
    } while (i < n);
}
"""
INDEXED = """
int f(unsigned char *input, unsigned char count) {
    unsigned char *cursor = input;
    unsigned char *anchor;
    unsigned char limit;
    unsigned int index;
    int sum;
    limit = count;
    index = 0;
    sum = 0;
    anchor = cursor + OFF;
    do {
        sum += anchor[((s32) (index * STR)) - 1] + anchor[index * STR];
        cursor += STR;
        index += 1;
    } while (index < limit);
    return sum;
}
"""
EDITS = [("lead += 3;", "lead += 4;"), ("lead += 3;", "if (n) lead += 3;"), ("consume(", "base++; consume("), ("consume(", "take_address(&(base)); consume("),
         ("consume(", "entry: consume("), ("consume(", "case 1: consume("), ("while (i < n)", "while (i < n && base++)"), ("+ -1)", "+ -3)"),
         ("i += 1;", "take_pointer(lead); i += 1;"), ("u8 *base;", "unsigned short *base;"), ("void *lead", "u8 *lead"), ("cursor += 3;", "if (sum) cursor += 3;"),
         ("anchor = cursor + 2;", "anchor = cursor + 2;\n    cursor++;"), ("index += 1;", "index += 1;\n        anchor++;"), ("do {", "do { int k;"),
         ("sum += ", "sum += limit + "), ("- 1]", "- 2]"), ("+ 0)", "+ 1)"), ("while (index < limit)", "while (index <= limit)"), ("unsigned char limit;", "int limit;"),
         ("unsigned int index;", "float index;"), ("sum = 0;", "sum = 0; goto L; L:"), ("lead = base", "{ unsigned short *base = words;\n lead = base")]
HEADERS = ["", "", "", "#define lead 1\n", "#define base2 (base)\n", "typedef unsigned char u8;\n"]


def args(rng):
    stride = rng.choice(["3", "3", "4", "2", "5", "8", "0x10", "40", "1"])
    off = rng.choice(["2", "2", "1", "3", "0", "5", "0x1"])
    shape = rng.choice([CURSOR, INDEXED, CURSOR + INDEXED])
    src = shape.replace("STR", stride).replace("OFF", off)
    src = mutate(rng, src, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    name = ("scan" if shape is CURSOR else "f") if rng.random() < .95 else rng.choice(["scan", "f", "g"])
    if shape is not CURSOR and shape is not INDEXED:
        name = rng.choice(["scan", "f"])
    return [src, name, rng.choice(HEADERS)]


FUNCTIONS = {"parallel_byte_cursors.variants": args}
