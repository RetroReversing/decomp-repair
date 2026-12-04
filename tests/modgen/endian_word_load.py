"""Generators for endian_word_load.variants: m2c's draft of a swapping loader (the module's own test draft), mutated so each of its
steps fires, fails or half-fires."""
from . import common

SWAP_S = '((((word & 0xFF) << 8) + ((u32) (word & 0xFF00) >> 8)) << 0x10) + (((top & 0xFF) << 8) + (top >> 8))'
SWAP_A = '((((at & 0xFF) << 8) + ((u32) (at & 0xFF00) >> 8)) << 0x10) + (((top_2 & 0xFF) << 8) + (top_2 >> 8))'

DRAFT = f'''extern s32 D_80001000;
extern s32 D_80001004;
extern M2C_UNK D_80002000;
extern M2C_UNK D_B0001000;

s32 load(u8 *arg0) {{
    s32 out;
    s32 size;
    s32 buffer;
    s32 buffer_2;
    u32 at;
    u32 word;
    u32 top;
    u32 top_2;
    void *from;
    void *entry;

    buffer = ((u32) (D_80001000 + 0xF) >> 4) * 0x10;
    read(0, (s32) &D_B0001000, buffer);
    read(1, (s32) &D_B0001000, buffer);
    entry = find(buffer, arg0);
    if (entry != NULL) {{
        word = M2C_FIELD(entry, u32 *, 0x24);
        at = M2C_FIELD(entry, u32 *, 0x20);
        buffer_2 = ((u32) (D_80001004 + 0xF) >> 4) * 0x10;
        top = word >> 0x10;
        size = ((u32) ({SWAP_S} + 0xF) >> 4) * 0x10;
        top_2 = at >> 0x10;
        from = {SWAP_A} + &D_B0001000;
        read(2, (s32) from, buffer_2, size);
        out = ((u32) (&D_80002000 + 0xF) >> 4) * 0x10;
        unpack(buffer_2, out);
        return out;
    }}
    return 0;
}}
'''

# the same loader written the way a second shape of m2c output has it: the swap summed into a call argument, a cursor, plain copies
ARG = DRAFT.replace("from = " + SWAP_A + " + &D_B0001000;\n        read(2, (s32) from, buffer_2, size);",
                    "read(2, (s32) (&D_B0001000 + at), buffer_2, size);")
COPY = DRAFT.replace("size = ((u32) (" + SWAP_S + " + 0xF) >> 4) * 0x10;", "size = " + SWAP_S + ";")

EDITS = [
    ("u32 word;", "s32 word;"), ("u32 top;", "s32 top;"), ("u32 at;", "s32 at;"), ("u32 top_2;", "u32 top_2; u32 more;"), ("0x10", "16"), ("    u32 top;\n", ""), ("    s32 buffer_2;\n", ""),
    ("    void *from;\n", ""), ("buffer = ((u32)", "buffer = ((u32)  "), ("    return 0;", "    while (D_80001000) {}\n    return 0;"), ("unpack(buffer_2, out);", "unpack(buffer_2, out, word);"),
    ("read(1,", "read(1, size,"), ("D_80001004", "D_80001000"), ("buffer_2 = ((u32) (D_80001004 + 0xF) >> 4) * 0x10;", "buffer_2 = D_80001004;"),
    ("size = ((u32)", "size = 1; size = ((u32)"), ("top = word >> 0x10;", "top = (u32) word >> 0x10;"), ("top = word >> 0x10;", "top = word >> 0x10; top = 0;"), ("extern M2C_UNK D_B0001000;", "extern M2C_UNK D_B0001000[];"),
    ("extern M2C_UNK D_80002000;", "extern M2C_UNK D_80002000[];"), ("return out;", "return word;"), ("0xFF00", "0xFF0"), ("read(2,", "read(2, repair_base,"), ("&D_B0001000", "D_B0001000"), ("(s32) &D_B0001000", "&D_B0001000"),
    ("out = ((u32) (&D_80002000", "out = ((u32) (D_80002000"), ("if (entry != NULL) {", "if (entry) {"), ("    return 0;\n}", "    return 1;\n}"), ("s32 size;", "u32 size;"), ("s32 buffer;", "u32 buffer;"),
    ("word = M2C_FIELD(entry, u32 *, 0x24);\n        at = M2C_FIELD(entry, u32 *, 0x20);\n        buffer_2", "buffer_2 = 0;\n        word = M2C_FIELD(entry, u32 *, 0x24);\n        buffer_2"),
    ("\n\n    buffer", "\n    buffer"), ("read(0, (s32) &D_B0001000, buffer);", "read(0, (s32) &D_B0001000, buffer); read(5, (s32) &D_B0001000, 1);"), ("(s32) &D_B0001000, buffer_2", "(s32) &D_B0001000, 4"),
    ("D_80001000 + 0xF", "D_80001000 + 0xE"), ("*0x10", "*0x20"), ("entry = find(buffer", "entry = find(buffer_2"), ("out;", "out; s32 repair_base2;"),
]


def args(rng):
    base = rng.choice([DRAFT] * 5 + [ARG, COPY])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    if rng.random() < .02:
        src = ""
    return [src, "load" if rng.random() < .95 else "nope", ""]


FUNCTIONS = {"endian_word_load.variants": args}
