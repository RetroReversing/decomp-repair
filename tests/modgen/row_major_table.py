"""Generators for row_major_table (tests/module_diff.py): the two-table KMC function of tests/test_row_major_table.py, mutated."""
from modgen.common import mutate

SOURCE = '''extern u8 gStart[];
extern s32 gCount;
void bump(void *);
void f(void *arg0)
{
  s32 *p;
  s32 *q;
  s32 rowsum;
  s32 col;
  s32 row;
  u8 *base;
  void *rec;
  rec = *(void **) ((char *) arg0 + 0x6C);
  p = (&gCount) + (*((u8 *) (((char *) rec) + 0x33))) * 7;
  p += *((u8 *) (((char *) rec) + 0x34));
  if ((*p) == *((s32 *) ((char *) rec + 0x18)))
  {
    bump(rec);
  }
  p = (&gCount) + (*((u8 *) (((char *) rec) + 0x33))) * 7;
  p += *((u8 *) (((char *) rec) + 0x34));
  *p += 1;
  col = *((u8 *) (((char *) rec) + 0x34));
  row = (*((u8 *) (((char *) rec) + 0x33)));
  rowsum = row * 7;
  q = &gCount;
  q += rowsum;
  q += col;
  base = gStart;
  if ((*q) == *(s32 *)(col * 4 + (rowsum * 4 + base)))
  {
    bump(arg0);
  }
}
'''
EDITS = [
    ("  *p += 1;\n", "  *p += 1;\n  bump(p);\n"), ("  rec = *", "  bump(&gCount);\n  rec = *"), ("(&gCount) + (*((u8 *) (((char *) rec) + 0x33))) * 7;", "(&gCount) + col + row * 7;"),
    ("rowsum = row * 7;", "rowsum = row * 9;"), ("rowsum = row * 7;", "rowsum = row * 010;"), ("rowsum = row * 7;", "rowsum = row * 0x7UL;"), ("  col = *", "  row = 2;\n  col = *"),
    ("  q += col;\n", "  q += col;\n  row++;\n"), ("extern u8 gStart[];", "extern unsigned char gStart[];"), ("extern s32 gCount;", "extern int gCount;"),
    ("extern s32 gCount;", "extern u32 gCount;"), ("base = gStart;", "base = gStart; base = gStart;"), ("  base = gStart;\n", "  base = gStart2;\n"),
    ("bump(rec);", "bump(rec); asm(\"nop\");"), ("p += *((u8", "p += 0 + *((u8"), ("  q = &gCount;", "  q = &gStart;"), ("* 7;\n  p +=", "* 8;\n  p +="),
    ("(*p) ==", "(*p) == (*p) +"), ("(*q) ==", "(*q) + 1 =="), ("if ((*p)", "if (x && (*p)"), ("  rowsum = row * 7;\n", ""), ("col * 4 + (rowsum * 4 + base)", "col * 4 + (rowsum * 4 + base2)"),
    ("rowsum * 4", "row * 4"), ("extern u8 gStart[];", "extern u8 gStart[];\nextern s32 gOther;"), ("*p += 1;", "*p += 1; *p = 3;"), ("s32 *q;", "s32 *q; s32 *r;"),
    ("  p = (&gCount)", "  p = &gCount;\n  p += row;\n  p += col;\n  p = (&gCount)"),
]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"row_major_table.variants": args}
