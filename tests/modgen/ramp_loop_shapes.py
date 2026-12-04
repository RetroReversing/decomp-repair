"""Generators for ramp_loop_shapes (tests/module_diff.py): m2c's clamped colour-ramp loop, with edits that break or extend each shape."""
from .common import mutate

SOURCE = """extern s32 gColor;
extern void *gState;
extern void *gMenu;
void step(void)
{
  s32 prod;
  s32 alpha;
  s32 out;
  s32 i;
  void *menu;
  void *rows;
  alpha = 0;
  i = 0;
  {
    void *entry = gState;
    {
      void *loopRows = entry;
      s32 *flags = &gColor;
      do
      {
        s32 diff = *((s16 *) (((char *) entry) + 0x32));
        alpha = 0xFF;
        if (diff < 0)
        {
          prod = ((-diff) * 0x16) & 0xFFFFu;
          if (prod >= 0)
          {
            if (prod >= 0x100)
            {
              out = 0;
            }
            else
            {
              out = 0xFF - prod;
            }
          }
          else
          {
            out = 0xFF;
          }
          alpha = out;
        }
        *((s32 *) (((char *) loopRows) + 0x10)) = (s32) (((*flags) & (~0xFF)) | (alpha & 0xFFFF));
        i += 1;
      }
      while (i < 4);
    }
    *((u16 *) (((char *) gState) + 0x32)) += 6;
    do
    {
      menu = gMenu; out = 0x96;
    }
    while (0);
  }
}
"""

EDITS = [("& 0xFFFFu", "& 0xFFFF"), ("& 0xFFFFu", ""), ("(-diff) * 0x16", "(-diff) * (alpha + 1)"), ("    s32 prod;\n", ""), ("    s32 prod;\n", "    int prod;\n"),
         ("(alpha & 0xFFFF)", "(alpha & 0xFF)"), ("(alpha & 0xFFFF)", "alpha"), ("(alpha & 0xFFFF)", "(alpha & 0xFFFF) + (alpha & 0xFF)"),
         ("      s32 *flags = &gColor;\n", ""), ("      s32 *flags = &gColor;\n", "      s32 *flags = &gColor;\n      flags = 0;\n"), ("(*flags)", "flags[0]"),
         ("(*flags)", "*(*flags)"), ("*((u16 *) (((char *) gState) + 0x32)) += 6;", "*((u16 *) (((char *) gState) + 0x32)) += 6;\n    x = 1;"),
         ("      menu = gMenu; out = 0x96;", "      menu = gMenu;"), ("      menu = gMenu; out = 0x96;", ""), ("0xFF - prod", "0x1FF - prod"), ("0xFF - prod", "255 - prod"),
         ("out = 0xFF;", "out = 12345;"), ("      do\n      {\n        s32 diff", "      while (0)\n      {\n        s32 diff"), ("    alpha = 0;\n", ""),
         ("prod = ((-diff)", "prod = (diff"), ("*((u16 *) (((char *) gState)", "*((s64 *) (((char *) gState)"), ("*((u16 *) (((char *) gState) + 0x32)) += 6;", "*((u16 *) (((char *) gState) + 0x32)) += 6 + k;"),
         ("      void *loopRows = entry;\n", ""), ("  s32 out;\n", "  s32 out;\n  s32 rmwOld;\n"), ("    do\n    {\n      menu", "    do\n    {\n      i = 0; menu")]


def variants(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, "step" if rng.random() < .96 else "nothere"]


FUNCTIONS = {"ramp_loop_shapes.variants": variants}
