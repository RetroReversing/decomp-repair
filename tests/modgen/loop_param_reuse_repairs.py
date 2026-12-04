"""Generators for loop_param_reuse_repairs: a loop that reuses a parameter as its offset, and a dead call-argument temp."""
from .common import mutate

SOURCE = '''extern char T[];
void g(u8, u8, u8);
s32 f(s32 arg0, s32 arg1)
{
  s32 result = -1;
  s32 handle;
  s32 idx;
  u32 low;
  handle = h();
  if (handle != -1)
  {
    low = arg1 & 0x7f;
    while (handle != -1) {
    idx = handle & 0xff;
    arg1 = idx * 0x1a0;
    if (*((s32 *) (T + arg1)) != handle)
    {
      return result;
    }
    result = (u8) idx;
    g(0x84, result, T[arg1]);
    g(0x85, result, low & 0xff);
    handle = *((s32 *) (T + (idx * 0x1a0)));
    result = 0;
    }
  }
  return result;
}
'''
EDITS = [("s32 arg0, s32 arg1", "s32 arg1, s32 arg0"), ("s32 arg0, ", ""), ("s32 arg0, s32 arg1", "void (*arg0)(int), s32 arg1[4]"), ("s32 arg0, s32 arg1", "s32 arg0, s32 arg1, s32 arg2"),
         ("s32 arg0, s32 arg1", "void"), ("s32 arg0, s32 arg1", "s32 arg0, s32 (*arg1)(s32, s32)"), ("    idx = handle & 0xff;\n", "    idx = (handle & 0xff) + arg1;\n"),
         ("low = arg1 & 0x7f;", "low = arg1 & 0x7f;\n    flag = low + arg1;"), ("low = arg1 & 0x7f;", "low = arg1++ & 0x7f;"), ("low = arg1 & 0x7f;", "low = (arg1 & 0xFFFF) >> 7;"),
         ("    result = 0;\n", ""), ("    result = 0;\n", "    result = 1;\n    use(result);\n"), ("    result = (u8) idx;\n", "    result = idx;\n"), ("g(0x84, result,", "g(0x84, 2 + result,"),
         ("g(0x85, result, low & 0xff);", "g(0x85, result, low & 0xff); use(&arg1);"), ("while (handle != -1) {", "again:"), ("while (handle != -1) {", "for (;;) {"),
         ("arg1 = idx * 0x1a0;", "arg1 += idx * 0x1a0;"), ("T[arg1]", "T[arg1] + arg1"), ("  s32 idx;\n", "  s32 idx;\n  s32 low2;\n"), ("low & 0xff", "low2"), ("low = arg1", "low = foo(arg1)"),
         ("result = (u8) idx;", "result = (u8) idx;\n    result = idx;"), ("u32 low;", "u32 low;\n    s32 arg5;"), ("    }\n  }", "    }\n  arg1 = 3;\n  }"), ("  s32 result = -1;\n", "  s32 result = -1;\n  result = 4;\n")]


def args(rng):
    a = [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3)), "f" if rng.random() < .95 else "zz"]
    if rng.random() < .2:
        a.append(rng.choice([1, 2, 3, 8]))
    return a


FUNCTIONS = {"loop_param_reuse_repairs.variants": args,
             "loop_param_reuse_repairs.alias_variants": lambda rng: args(rng)[:2],
             "loop_param_reuse_repairs.temp_variants": lambda rng: args(rng)[:2]}
