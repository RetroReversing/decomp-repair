"""Generators for loop_preheader_role_reuse (tests/module_diff.py): the test's text-layout function, with its pieces toggled."""
import re

TEMPLATE = '''void layout(u8 *text, s32 width, s32 lines, f32 size)
{
  char line[0x200];
  s8 out[0x208];
  f32 scale_f;
  s16 count;
  s32 flag;
  s32 n;
  s32 done;
  s32 i;
  s8 *start;
  s8 *p;
  s32 len;
  void *obj;
  done = 0;
  do
  {
    flag = 0;
    if (*text == '.')
    {
      flag = 1;
    }
    if (flag != 0)
    {
      done = 1;
    }
    text++;
  }
  while (done == 0);
  p = out;
  while (*p != 0)
  {
    n = 0;
    start = p;
    scan:
    p++;
    flag = *p == 0;
    if (flag | (n >= lines))
    {
      len = p - start;
      memcpy(line, start, len);
    }
    ++n;
  }
  count = G;
  if (count != 0)
  {
    scale_f = size / ((f32) count);
    i = 0;
    if (count > 0)
    {
      do
      {
        obj = ((void **) &T)[i];
        if (obj != NULL)
        {
          *((s16 *) (((char *) obj) + 0x30)) = (s16) ((s32) scale_f);
          *((f32 *) (((char *) obj) + 0x14)) = (f32) (4096.0f / scale_f);
        }
        i += 1;
      }
      while (i < count);
    }
  }
}
'''


def variants(rng):
    t = TEMPLATE
    swaps = [
        ("  s16 count;", rng.choice(["  s16 count;"] * 3 + ["  s32 count;", "  short count;", "  u16 count;", "  int count;", "  s32 *count;"])),
        ("  f32 scale_f;", rng.choice(["  f32 scale_f;"] * 6 + ["  f64 scale_f;", "  f32 *scale_f;", "  f32 scale;", "  f32 scale_f, q;"])),
        ("  s8 *start;", rng.choice(["  s8 *start;"] * 4 + ["  s32 start;", "  u8 *start;", "  char *start;"])),
        ("      flag = 1;", rng.choice(["      flag = 1;"] * 4 + ["      flag = 2;", "      done = 1;"])),
        ("    ++n;", rng.choice(["    ++n;", "    n++;", "    n += 1;", "    n = n + 1;"])),
        ("      memcpy(line, start, len);", rng.choice(["      memcpy(line, start, len);"] * 4 + ["      memcpy(line, start + 1, len);", "      foo(start);", "      foo(line, n, start);"])),
        ("(s16) ((s32) scale_f)", rng.choice(["(s16) ((s32) scale_f)"] * 4 + ["(s16) scale_f", "((s32) scale_f)", "(s32) scale_f"])),
        ("(f32) (4096.0f / scale_f)", rng.choice(["(f32) (4096.0f / scale_f)"] * 4 + ["(f32) (4096.0 / scale_f)", "(f32) (1.f / scale_f)", "(f32) (2.5f / scale_f)"])),
        ("  s32 flag;", rng.choice(["  s32 flag;"] * 5 + ["  int flag;", "  s8 flag;", "  s32 flag, other;"])),
        ("  while (done == 0);", rng.choice(["  while (done == 0);", "  while (done == 0);", "  while (i < done);"])),
        ("      while (i < count);", rng.choice(["      while (i < count);"] * 5 + ["      while (i < n);", "      while (obj < count);", "      while (i.x < count);", "      while (i < other);"])),
        ("    if (count > 0)", rng.choice(["    if (count > 0)"] * 4 + ["    iff (count > 0)", "    while (1) if (count > 0)"])),
    ]
    for a, b in swaps:
        t = t.replace(a, b, 1)
    if rng.random() < .15:
        t = t.replace("    i = 0;\n", "    i = 0;\n    scale_f = 2.0f;\n", 1)
    if rng.random() < .1:
        t = t.replace("  s32 len;\n", "  s32 len;\n  s32 scale;\n  s32 flag_late;\n", 1)
    if rng.random() < .15:
        t = t.replace("  count = G;", "  flag = 5;\n  count = G;", 1)
    if rng.random() < .1:
        t = t.replace("  done = 0;", "  done = 0; /* flag = 1; */", 1)
    if rng.random() < .1:
        t = t.replace("    scan:\n", "    scan: n = 0;\n", 1)
    if rng.random() < .1:
        t = t.replace("    n = 0;\n", "    n = 0;\n    goto n;\n", 1)
    if rng.random() < .1:
        t = re.sub(r"  s32 n;\n", "  s32 n;\n  s32 m;\n", t, count=1)
    name = rng.choice(["layout"] * 20 + ["other"])
    return [t, name]


FUNCTIONS = {"loop_preheader_role_reuse.variants": variants}
