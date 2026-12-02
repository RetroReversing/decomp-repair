"""Generators for declaration_scope_sink_repairs (tests/module_diff.py): the spawner, switch-array and segment sources of its tests, mutated."""
from modgen.common import mutate

SOURCE = """void *spawn(void *arg0, s32 arg1)
{
  u16 len;
  s32 flag;
  void *obj;
  obj = make(0x10);
  flag = arg1 & 1;
  if (obj != NULL)
  {
    len = measure(arg0);
    fill(obj, len);
    use(obj, len);
  }
  return obj;
}
"""
ARRAYS = """void spawn(u8 *arg0, void *arg1, s32 kind)
{
  volatile u64 padding;
  u8 sp20;
  u8 sp21;
  f32 sp30[3];
  find(arg0, &sp20, &sp21);
  switch (kind)
  {
    case 1:
      break;
    case 2:
      sp30[0] = *(f32 *) (arg0 + 0x24);
      rotate(arg1, sp30);
      break;
  }
}
"""
SEGMENT = """s32 spawn(Vec3 *a, Vec3 *b, s32 n)
{
  Vec3 v0;
  Vec3 v1;
  Vec3 v2;
  f32 t;
  f32 sign;
  s32 i;
  for (i = 0; i < n; i++)
  {
    t = a[i].x;
    if (t > 0.0f)
    {
      v0 = a[i]; v1 = v0; v2 = v1;
      b[i] = v2;
    }
    else
    {
      sign = -1.0f;
      if (b[i].y < 0.0f)
      {
        sign = 1.0f;
      }
      b[i].z = sign * t;
    }
  }
  return i;
}
"""
EDITS = [
    ("return obj;", "return len ? obj : 0;"), ("if (obj != NULL)", "while (obj != NULL)"), ("fill(obj, len);", "fill(obj, &len);"),
    ("obj = make(0x10);", "asm(\"nop\");"), ("  s32 flag;\n", "  s32 flag;\n  s32 wide;\n"), ("len = measure(arg0);", "wide = 3;\n    len = measure(arg0);\n    use(obj, wide);"),
    ("  switch (kind)", "  sp30[1] = 0;\n  switch (kind)"), ("  switch (kind)\n  {", "  while (kind--)\n  {"), ("  volatile u64 padding;\n", "  volatile u64 padding;\n  volatile u32 pad2;\n"),
    ("f32 sp30[3];", "f32 sp30[3][2];"), ("  u16 len;\n", "  u16 len;\n  u8 len;\n"), ("sign = 1.0f;", "int sign = 1;"), ("for (i = 0;", "while (i < 3 && ("),
    ("  f32 t;\n", "  f32 t;\n#define X 1\n"), ("      break;\n", "      do { f32 sp30; } while (0);\n      break;\n"), ("  return", "  {\n  u8 q;\n  q = 1;\n  }\n  return"),
    ("  Vec3 v0;\n", "  Vec3 *v0;\n"), ("    else\n", "    else if (n)\n"), ("kind", "else"), ("len", "return"), ("  s32 i;\n", "  s32 i;\n  unsigned char k;\n  k = 1;\n"),
]


def args(rng):
    src = rng.choice([SOURCE, ARRAYS, SEGMENT, SOURCE])
    src = mutate(rng, src, EDITS, rounds=(0, 1, 1, 2, 3))
    return [src, "spawn" if rng.random() < .96 else "g"]


FUNCTIONS = {"declaration_scope_sink_repairs.variants": args, "declaration_scope_sink_repairs.array_variants": args}
