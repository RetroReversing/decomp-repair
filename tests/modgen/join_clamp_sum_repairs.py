"""Generators for join_clamp_sum_repairs (tests/module_diff.py): the clamp, copy-across-join and wide-sum shapes of tests/test_join_clamp_sum_repairs.py."""

CLAMP = """s32 f(void *state) {
  %(t)s temp_v1;
  u8 var_s1_2;
  temp_v1 = *((u8 *) (((char *) state) + 0x30));
  if ((temp_v1 + 1) < (%(lim)s + 1))
  {
    var_s1_2 = temp_v1;
  }
  else
  {
    var_s1_2 = 0xFF;
  }
  return var_s1_2;
}
"""

COPY = """void g(void *arg0, void *entry)
{
  void *temp_a0;
  void *temp_v1_2;
  %(extra)s
  f32 temp_fv1;
  s32 var_v1;
  temp_v1_2 = *((void **) (((char *) entry) + 8));
  if (temp_v1_2 %(cmp)s)
  {
    %(mid)s
    *((u8 *) (((char *) temp_v1_2) + 0x29)) = var_v1;
    %(other)s
    *((u8 *) (((char *) temp_a0) + 0x29)) = 0;
  }
}
"""
DIAMOND = """temp_fv1 = *((f32 *) (((char *) arg0) + 0xC));
    if (!(temp_fv1 >= 2147483648.0f))
    {
      var_v1 = (s32) temp_fv1;
    }
    else
    {
      var_v1 = ((s32) (temp_fv1 - 2147483648.0f)) | 0x80000000;
    }"""

SUM = """void h(void *dst, void *src, s32 var_v1)
{
  %(pre)s
  *((s16 *) (((char *) dst) + 0x22)) = (%(ty)s) (%(sum)s);
}
"""


def pick(rng, xs):
    return rng.choice(xs)


def clamp(rng):
    return CLAMP % {"t": pick(rng, ["u8", "u8", "u16", "unsigned  char", "unsigned short", "s32", "unsigned\tchar"]),
                    "lim": pick(rng, ["0xFFU", "0xFF", "255", "0x100U", "0xFFFFU", "0xFFFF", "0100", "0x10000"])}


def copy(rng):
    mid = pick(rng, [DIAMOND, DIAMOND, DIAMOND, "var_v1 = (s32) temp_fv1;", "temp_a0 = NULL;", "if (c) {\n      x = 1;\n    }\n    temp_a0 = 0;"])
    other = pick(rng, ["temp_a0 = *((void **) (((char *) entry) + 8));", "temp_a0 = temp_v1_2;", "", "temp_a0++;"])
    src = COPY % {"extra": pick(rng, ["", "void *temp_a1;"]), "cmp": pick(rng, ["!= NULL", "", "!= NULL "]), "mid": mid, "other": other}
    if rng.random() < .2:
        src = src.replace("temp_a0 = *((void **)", "temp_a0 = *((void **)", 1).replace("*((u8 *) (((char *) temp_a0) + 0x29)) = 0;", "temp_v1_2 = 0;\n    *((u8 *) (((char *) temp_a0) + 0x29)) = 0;")
    if rng.random() < .15:
        src = src.replace("    }\n    *((u8 *)", "    }\n    else\n    {\n      var_v1 = 4;\n    }\n    *((u8 *)", 1)
    return src


def wsum(rng):
    s = pick(rng, ["var_v1 + (*((u16 *) (((char *) src) + 0x1A)))", "var_v1 + 1 + 2", "get(var_v1) + 2", "var_v1+2", "a + b", "(a + b) + c", "var_v1 + sizeof(int)", "var_v1 ++ + 2", "a -- + 2",
                   "x[1] + y[2 + 3]"])
    pre = pick(rng, ["", "s32 wide_sum;", "s32 wide_sum_2;"])
    return SUM % {"pre": pre, "ty": pick(rng, ["s16", "u16", "s8", "u8", "s32"]), "sum": s}


def args(rng):
    src = pick(rng, [clamp, copy, wsum, wsum])(rng)
    if rng.random() < .15:
        src += pick(rng, [clamp, copy, wsum])(rng).replace("f(", "f2(").replace("g(", "g2(").replace("h(", "h2(")
    return [src, pick(rng, ["f"] * 3 + ["g"] * 3 + ["h"] * 3 + ["x"])]


FUNCTIONS = {"join_clamp_sum_repairs.variants": args}
