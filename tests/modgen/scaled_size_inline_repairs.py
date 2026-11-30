"""Generators for scaled_size_inline_repairs (tests/module_diff.py): the size-scale function and the repeated unsigned offset of the module's tests."""

SOURCE = '''extern s16 gFlag;
extern s32 gBuf;
s32 heapAlloc(s32, s32);
extern s32 *gSlots[];
void f(void)
{
  s32 size;
  s32 buf;
  s32 i;
  size = 0x800;
  if (gFlag != 0)
  {
    size = 0x4000;
  }
  size *= 8;
  gBuf = heapAlloc(size, 0);
  for (i = 0; i < 3; i++)
  {
    if (gSlots[i] != 0)
    {
      buf = gBuf;
      gSlots[i][0] = buf;
      gSlots[i][1] = buf + size;
    }
  }
}
'''
EDITS = [("size *= 8;", "size <<= 3;"), ("size *= 8;", "size = size * 8;"), ("size *= 8;", "size = size << 3;"), ("size *= 8;", "size *= 1;"), ("size *= 8;", "size <<= 0;"),
         ("size *= 8;", "size *= 08;"), ("size *= 8;", "size *= 0x10;"), ("  size *= 8;", "  size *= 8;\n  size += 1;"), ("buf + size", "buf"), ("heapAlloc(size, 0)", "heapAlloc(1, 0)"),
         ("  size *= 8;", "  if (gFlag)\n  {\n    size *= 8;\n  }"), ("buf + size;", "(unsigned short) (buf + size);"), ("buf + size;", "(u16) (buf + size);"),
         ("buf + size;", "(unsigned short) (buf + size) + size;"), ("s32 size;", "u32 size;"), ("s32 size;", "int size;"), ("s32 size;", "unsigned size;"), ("s32 buf;", "s32 buf, q;"),
         ("heapAlloc(size, 0)", "heapAlloc(&size, 0)"), ("buf + size", "buf + size++"), ("size = 0x800;", "size == 0x800;"), ("size = 0x800;", "size -= 1;"), ("void f", "int f"),
         ("size *= 8;", "size *= 8; size *= 4;"), ("size *= 8;", "size *=\t8;  "), ("s32 buf;", "s32 buf;\n  s32 count;")]
OFFSET = '''
typedef unsigned int u32;
void use(u32);
u32 f(u32 start) {
    u32 words[2];
    words[0] = start;
    use(start + (((words[0] >> 6) * 40) + 256));
    return start + (((words[0] >> 6) * 0x28) + 0x100);
}
'''
OFFSET_EDITS = [("u32 words[2]", "int words[2]"), (">> 6) * 40", ">> 7) * 40"), ("    use(", "    { int words[2]; use("), ("    use(", "    { int zero = 0, words[2]; use("), (" + 256));", " + 256)); }"),
                ("0x28", "40"), ("0x100", "256"), ("0x100", "0400"), (">> 6", ">> 0"), (">> 6", ">> 40"), ("* 40", "* 1"), ("* 40", "* 0x100000000"), ("+ 256", "+ 0x1ffffffff"),
                ("u32 words[2];", "unsigned words[2];"), ("u32 words[2];", "unsigned int words[2];"), ("words[0] = start;", "words[0] = start; words[1] = 1;"), ("return start", "return words[1] + start"),
                ("words[0] >> 6", "words[1] >> 6"), ("u32 f", "int f"), ("void use(u32);", "#define words 1"), ("void use(u32);", "#undef u32"), ("u32 words[2];", "u32 words[2]; u32 words2[3];"),
                ("    return", "    use(((words[0] >> 3) * 5) + 7);\n    use(((words[0] >> 3) * 5) + 7);\n    return"), ("words[0] = start;", "u32 q = 1, words2[1];")]


def pick(rng, src, edits, rounds):
    for _ in range(rng.choice(rounds)):
        old, new = rng.choice(edits)
        src = src.replace(old, new, 1)
    return src


def args(rng):
    if rng.random() < .55:
        src = pick(rng, SOURCE, EDITS, (0, 0, 1, 1, 2))
    else:
        src = pick(rng, OFFSET, OFFSET_EDITS, (0, 0, 1, 1, 2))
    return [src, rng.choice(["f"] * 14 + ["g"]), rng.choice([4, 4, 4, 0, 1, 2, 6])]


FUNCTIONS = {"scaled_size_inline_repairs.variants": args}
