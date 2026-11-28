"""Generators for draft_scaffold_combo (tests/module_diff.py): the display-list loop of the module's test, each of the four
edits present or removed, so the one-to-four-edits combinations all occur."""
from . import common

CODE = """typedef int s32;
typedef float f32;
typedef unsigned int u32;
typedef unsigned char u8;
extern void draw(s32, s32, u32);
extern void put(u32);

void f(f32 *p, void *node, s32 want)
{
  volatile struct { int unused; int filter; } stack;
#define sp14 stack.filter
  f32 fx;
  s32 ix;
  u32 word;
  u8 low;
  sp14 = want;
  fx = p[0] + p[1];
  ix = fx;
  word = *(u32 *) node;
  low = (u8) word;
  while (node != 0)
  {
    if (sp14 == 3)
    {
      low = word & 0xFF;
      draw(ix, 0, (word & 0xFF00) | ((word >> 0x18) << 0x18) | (word & (0xFF0000 & 0xFFFFu)));
      put(word & 0xFF);
    }
    node = *(void **) node;
  }
}
"""


def variants(rng):
    src = CODE
    if rng.random() < .25:
        src = src.replace("ix = fx;", "ix = 0;")
    if rng.random() < .25:
        src = src.replace("low = word & 0xFF;", "low = 1;")
    if rng.random() < .25:
        src = src.replace("0xFF0000 & 0xFFFFu", "0xFF0000")
    if rng.random() < .2:
        src = src.replace("volatile struct", "struct")
    if rng.random() < .15:
        src = src.replace("sp14 == 3", rng.choice(["want == 3", "sp14 == 4"]))
    if rng.random() < .1:
        src += "\n" + common.c_text(rng, 5)
    return [src, rng.choice(["f"] * 9 + ["g"]), rng.choice(["", "", "#define fx 1"])]


FUNCTIONS = {"draft_scaffold_combo.variants": variants}
