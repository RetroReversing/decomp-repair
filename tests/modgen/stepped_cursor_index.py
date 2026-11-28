"""Generators for stepped_cursor_index (tests/module_diff.py): the canonical-code builder's code-assignment pass, mutated."""

ASSIGN = '''extern u32 D_800B283C[];
void f(u32 c, u32 *out)
{
  u32 *q;
  u32 i;
  u32 k;
  i = 0;
  k = 0;
  if (c != 0) {
    u32 off = 0;
    q = D_800B283C;
    do {
      if (*q == c) {
        do {
          out[k] = i;
          i++;
          off += 4;
          q++;
          k++;
        } while (D_800B283C[k] == c);
      }
      i *= 2;
      c++;
    } while (*(u32 *)((char *)D_800B283C + off) != 0);
  }
}
'''

MUTATIONS = [
    lambda s, r: s.replace('  if (c != 0) {\n', '  k = c;\n  if (c != 0) {\n'),
    lambda s, r: s.replace('          out[k] = i;', '          out[k] = (u32)q;'),
    lambda s, r: s.replace('u32 i;', 'volatile u32 i;'),
    lambda s, r: s.replace('off += 4;', 'off += 2;'),
    lambda s, r: s.replace('off += 4;', 'off += 8;'),
    lambda s, r: s.replace('    u32 off = 0;\n', '    s32 off = 0;\n'),
    lambda s, r: s.replace('    u32 off = 0;\n', ''),
    lambda s, r: s.replace('    q = D_800B283C;\n', ''),
    lambda s, r: s.replace('  k = 0;\n', ''),
    lambda s, r: s.replace('          q++;\n', '          q++;\n          q++;\n'),
    lambda s, r: s.replace('*(u32 *)((char *)D_800B283C + off)', '*(s16 *)((char *)D_800B283C + off)'),
    lambda s, r: s.replace('if (*q == c)', 'if (*q == c && *q != 0)'),
    lambda s, r: s.replace('if (*q == c)', 'if (c == 1)'),
    lambda s, r: s.replace('while (*(u32 *)((char *)D_800B283C + off) != 0)', 'while (c != 0)'),
    lambda s, r: s.replace('          k++;\n', '          k++;\n          off += 4;\n'),
    lambda s, r: s.replace('          i++;\n          off += 4;\n          q++;\n          k++;', '          off += 4;\n          q++;\n          k++;'),
    lambda s, r: s.replace('          off += 4;\n          q++;\n', '          q++;\n          off += 4;\n'),
    lambda s, r: s.replace('\n', '\r\n'),
    lambda s, r: s.rstrip('\n'),
    lambda s, r: s.replace('  }\n}\n', '  }\n  }\n}\n'),
    lambda s, r: s.replace('  k = 0;', '  k = 0; /* k = 1; */'),
    lambda s, r: s.replace('D_800B283C', 'tbl'),
    lambda s, r: s.replace('  u32 k;', '  u32 k;\n  u32 *q2;').replace('i *= 2;', 'i *= 2; q2 = q;'),
    lambda s, r: s.replace('      i *= 2;\n', '      k = 0;\n'),
    lambda s, r: s.replace('          i++;', '          i++; k = k;'),
]


def args(rng):
    s = ASSIGN
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        s = rng.choice(MUTATIONS)(s, rng)
    if rng.random() < .15:
        s = s.replace('(char *)', '(char*)')
    return [s, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"stepped_cursor_index.variants": args}
