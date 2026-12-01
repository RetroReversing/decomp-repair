"""Generators for loop_copy_address_stage (tests/module_diff.py): a record copy loop whose source pointer is set from a byte-array address
sum before the loop (the module's own test shape, with the parts of it varied)."""

ADDRS = [
    "(u16 *) (((gTable + 0x64) + (player * 0x178)) + ((id & 0xFF) * 0x12))",
    "(u16 *) (gTable + 0x64 + player * 0x178 + (id & 0xFF) * 0x12)",
    "(u16 *) ((gTable + (player * 0x178)) + (id * 0x12))",
    "(u16 *) (player * 0x178 + gTable + id * 0x12 + 8)",
    "(u16 *) (gTable + player * 0x178)",
    "(u16 *) (gTable + gCount * 0x178 + id * 2)",
    "(u32 *) (gTable + player * 4 + id * 8)",
    "(u16 *) (gTable + (s32) player * 0x10 + id * 0x2)",
    "(u16 *) (gTable + player * 0x10 + 0x08)",
    "(u16 *) (gTable + player * 010 + id * 2)",
    "gTable + id * 2 + player * 4",
]
COPIES = ["gText[(unsigned short) i] = src[i];"] * 4 + ["gText[i] = src[i];", "gText[i] = src[i]; mark(i);", "src[i] = gText[i];", "gText[i] = src[i + 1];",
                                                         "gText[(u16) (i)] = src[((u16) i)];"]
HEADS = ["for (i = 0; i < 8; i++)"] * 12 + ["for (i = 0; i < 0x10; ++i)", "for (i = 0; i < 200; i++)", "for (i = 0; i < 8; i += 1)", "for (i = 1; i < 8; i++)", "for (i = 0; i < 08; i++)"]
TAILS = ["done();"] * 4 + ["done(src);", "src = 0;", "src[1] = 2;"]


def args(rng):
    addr = rng.choice(ADDRS[:5] * 3 + ADDRS)
    copy = rng.choice(COPIES)
    head = rng.choice(HEADS)
    wrap = rng.choice(["do", "do", "plain"])
    body = f"    do\n    {{\n      {copy}\n    }}\n    while (0);\n" if wrap == "do" else f"    {copy}\n"
    ext = "extern char gTable[];\n" if rng.random() < .93 else "extern u16 gTable[];\n"
    ext += "extern u16 gText[];\n" if rng.random() < .93 else "extern u8 gText[];\n"
    decl = "  s32 i;\n  u16 *src;\n" if rng.random() < .95 else "  s32 i;\n  u32 *src;\n"
    if rng.random() < .1:
        decl += "  s32 stage_dst;\n"
    extra = "" if rng.random() < .8 else "  s32 *p = &player;\n"
    header = ""
    if rng.random() < .15:
        ext, header = "", ext
    src = (f"{ext}void pick(u16 id, s32 player, s32 gCount)\n{{\n{decl}{extra}  src = {addr};\n  {head}\n  {{\n{body}  }}\n  {rng.choice(TAILS)}\n}}\n")
    return [src, rng.choice(["pick"] * 19 + ["g"]), header]


FUNCTIONS = {"loop_copy_address_stage.variants": args}
