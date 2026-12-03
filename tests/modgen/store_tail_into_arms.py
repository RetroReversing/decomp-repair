"""Generators for store_tail_into_arms (tests/module_diff.py): the test's three-arm menu routine with a store after the chain."""
from .common import mutate

THREE = '''typedef struct { s32 word; u8 level; } Rec;
extern Rec *gRec;
extern s32 gTable[];
extern s32 D_A;
extern s32 D_B;

void f(s32 idx, s32 flags)
{
  Rec *sound;
  s32 var_v0;
  s32 var_a0;

  if (idx != 0)
  {
    sound = gRec;
    var_v0 = gTable[idx];
    var_a0 = 7;
  }
  else
  {
    if (flags & 0x80)
    {
      sound = gRec;
      var_v0 = D_A;
    }
    else
    {
      sound = gRec;
      var_v0 = D_B;
    }
    var_a0 = sound->level;
  }
  sound->word = (var_v0 & (~0xFF)) | var_a0;
}
'''

STORE = '  sound->word = (var_v0 & (~0xFF)) | var_a0;\n'
EDITS = [
    (STORE, '  if (flags)\n  {\n    sound->word = (var_v0 & (~0xFF)) | var_a0;\n  }\n  else\n  {\n    sound->word = (var_v0 & (~0xFF)) | var_a0;\n  }\n'),
    (STORE, '  if (flags)\n  {\n    sound->word = (var_v0 & (~0xFF)) | var_a0;\n  }\n  else\n  {\n    sound->word = var_a0;\n  }\n'),
    (STORE + '}', STORE + '  D_A = var_a0;\n}'),
    ('    var_v0 = gTable[idx];\n', ''),
    ('if (flags & 0x80)', 'if (var_a0 & 0x80)'),
    ('  if (idx != 0)\n  {\n', '  var_a0 = 1;\n  if (idx != 0)\n  {\n'),
    (STORE, '  D_A = 1;\n'),
    (STORE, '  D_A = var_v0;\n'),
    (STORE, '  var_a0 = var_v0;\n'),
    (STORE, '  return;\n'),
    (STORE, '  sound->word = f(var_v0);\n'),
    (STORE, '  sound->word = &var_v0;\n'),
    (STORE, '  sound->word = var_v0 + var_a0;\n  D_B = 1;\n'),
    ('  Rec *sound;\n', '  volatile Rec *sound;\n'),
    ('  s32 var_v0;\n', '  register s32 var_v0;\n'),
    ('  s32 var_v0;\n', '  s32 *var_v0;\n'),
    ('  s32 var_a0;\n', '  s32 var_a0;\n  s32 var_v0_1;\n'),
    ('    var_a0 = 7;\n', '    var_a0 = 7;\n    D_B = 2;\n'),
    ('    var_a0 = sound->level;\n', '    var_a0 = sound->level;\n    D_B = var_a0;\n'),
    ('    var_a0 = sound->level;\n', '    var_a0 += sound->level;\n'),
    ('      sound = gRec;\n      var_v0 = D_B;', '      var_v0 = D_B;\n      sound = gRec;'),
    ('    var_a0 = 7;', '    var_a0 == 7;'),
    ('  else\n  {\n    if', '  else if (D_B)\n  {\n    if'),
    ('  }\n  sound->word', '  }\n  g();\n  sound->word'),
    ('sound->word =', 'sound->word +='),
    ('sound->word = (var_v0 & (~0xFF)) | var_a0;', 'var_v0 = (var_v0 & (~0xFF)) | var_a0;'),
]


def args(rng):
    src = mutate(rng, THREE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"store_tail_into_arms.variants": args}
