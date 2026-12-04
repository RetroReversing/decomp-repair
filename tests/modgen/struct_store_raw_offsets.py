"""Generators for struct_store_raw_offsets (tests/module_diff.py): field stores beside a scalar global's store."""

RECORD = "typedef struct { u8 id; u8 next; u8 pad[2]; f32 t; s16 len; s16 pos; } Cursor;\n"
RECORDS = [RECORD, RECORD, RECORD, "typedef struct { s32 a; s16 b; u8 c; } Cursor;\n", "typedef struct X { u8 id; s16 pos; void *p; } Cursor;\n",
           "typedef struct { u8 id; Vec t; s16 pos; } Cursor;\n", "#pragma pack(1)\n" + RECORD, "typedef struct { u8 id; u32 *q; s16 pos; s16 len; } Cursor;\n"]
STORES = ["cur->len = 3;", "cur->pos = -1;", "cur->t = 0.01f;", "cur->id = 2;", "cur->pos += 4;", "cur->next |= 1;", "cur->pos == 3;", "cur->nope = 1;",
          "other->pos = 2;", "cur->pad = 0;", "cur->b = 1;", "cur->a = 2;", "cur->p = 0;", "cur->q = 0;", "cur->t <<= 2;"]
OTHERS = ["g();", "b |= 1;", "x = 2;", "{", "}", "if (b) {", "", "G = b;", "H = 1;", "G += 2;"]


def args(rng):
    lines = []
    for _ in range(rng.randint(2, 7)):
        lines.append(rng.choice(STORES) if rng.random() < .55 else rng.choice(OTHERS))
    if not any(l.startswith(("G ", "H ")) for l in lines):
        lines.insert(rng.randint(0, len(lines)), rng.choice(["G = b;", "H = 3;", "G |= 1;"]))
    body = "\n".join(rng.choice(["    ", "    ", "  ", "\t"]) + l for l in lines)
    glob = rng.choice(["extern u8 G;\n"] * 4 + ["extern volatile s16 G;\n", "extern u8 G;\nextern s32 H;\n", "u8 G2;\n", "extern f32 G;\n", "extern u8 G;\nextern int H;\n"])
    local = rng.choice([""] * 6 + ["    u8 G;\n", "    s16 pos;\n"])
    ptr = rng.choice(["Cursor *cur"] * 5 + ["Cursor *cur, Cursor *other", "Cursor cur", "Foo *cur", "Cursor *cur, Cursor *cur2"])
    src = f"{glob}void f({ptr}, u8 b) {{\n{local}{body}\n}}\n"
    header = rng.choice(["", "", RECORD])
    rec = rng.choice(RECORDS)
    if header:
        rec = rng.choice(["", rec])
    src = rec + src
    if rng.random() < .8:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 30 + ["zz"]), header]


FUNCTIONS = {"struct_store_raw_offsets.variants": args}
