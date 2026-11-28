"""Generators for counter_offset_local (tests/module_diff.py): loops stepping a byte offset beside the counter, mutated."""
from .common import mutate

SOURCE = '''void walk(s32 n)
{
  s32 i;
  s32 offset;
  for (i = 0, offset = 0; i < n; offset += 0x24, i++)
  {
    f32 t = *((f32 *) (((u8 *) (&D_80100020)) + offset));
    use((&D_80100018) + i * 9, t);
  }
}
'''
SCAN = '''void walk(u32 key)
{
  long i;
  s32 off;
  s32 h;
  off = 0;
  for (i = 0; i < n; i++, off += 0x1A0)
  {
    h = *((s32 *) (((char *) (&table)) + off));
    if (h == (key | i))
    {
      mark(h);
    }
  }
  off = key * 0xC;
  use(off);
}
'''
EDITS = [
    ("offset += 0x24, i++", "i++, offset += 36"), ("offset += 0x24, i++", "offset += 1, i++"), ("offset += 0x24, i++", "offset += 0x24, i += 2"),
    ("offset += 0x24, i++", "offset += 010, i++"), ("offset += 0x24, i++", "offset += 0x24UL, ++i"), ("offset += 0x24, i++", "offset += 0x20000, i += 1"),
    ("i++)", "i = i + 1)"), ("    use(", "    offset = 4;\n    use("), ("    use(", "    i++;\n    use("), ("}\n}\n", "}\n  use(offset, 0);\n}\n"),
    ("i = 0, offset = 0", "i = 0, offset = 4"), ("  s32 offset;\n", ""), ("  s32 offset;\n", "  u32 offset;\n"), ("  s32 offset;\n", "  float offset;\n"),
    ("i < n", "i < n && go"), ("{\n    f32", "{\n  case 1:\n    f32"), ("&D_80100020", "&D_80100020 + &offset"), ("offset)", "offset++)"),
    ("  off = key * 0xC;\n", ""), ("  off = key * 0xC;\n", "  use(off);\n"), ("  off = 0;\n", ""), ("  off = 0;\n", "  i = 0;\n"), ("  off = 0;\n", "  off = 0;\n  off = 0;\n"),
    ("off += 0x1A0", "off += 0x1A0, k++"), ("{\n    h", "{\n    goto x;\n    h"), ("  s32 off;\n", "  s32 off;\n  s32 off;\n"), ("(key | i)", "(key | off)"),
    ("off = 0;\n  for (i = 0;", "off = 0;\n\n  for (i = 0;"), ("  s32 h;\n", "  s32 h, off;\n"), ("walk", "walkk"),
]


def args(rng):
    src = mutate(rng, rng.choice([SOURCE, SCAN]), EDITS)
    return [src, rng.choice(["walk"] * 15 + ["f"])]


FUNCTIONS = {"counter_offset_local.variants": args}
