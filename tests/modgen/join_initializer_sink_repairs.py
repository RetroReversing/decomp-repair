"""Generators for join_initializer_sink_repairs (tests/module_diff.py): the three source shapes of its tests (join in the else arm, in the
then arm, after the statement), mutated."""
from modgen.common import mutate

A = '''void f(void *arg0, u16 *p) {
  int c = 0xFF;
  s32 v;
  u16 t;
  v = c;
  if (p[0] & 2)
  {
    t = p[1] + 1;
    p[1] = t;
    if (!(t & 0x10))
    {
      v = 0xBF;
      goto L;
    }
    *((s8 *) (((char *) arg0) + 0x7F)) = c;
  }
  else
  {
    L:
    *((s8 *) (((char *) arg0) + 0x81)) = v;
  }
}
'''
B = '''void f(u16 *p, u8 *q) {
  s32 v;
  v = 7;
  if (p[0] & 2)
  {
    v = 9;
    goto L;
  }
  p[1] = 0;
  L:
  q[0] = v;
}
'''
C = '''void f(u16 *p, u8 *q) {
  s32 v;
  v = 7;
  p[2] = 1;
  if (p[0] & 2)
  {
    L:
    q[0] = v;
  }
  else
  {
    v = 9;
    goto L;
  }
}
'''
D = '''void f(u16 *p, u8 *q) {
  s32 a;
  s32 b;
  a = 1;
  b = 2;
  if (p[0] & 2)
  {
    a = 3;
    b = 4;
    goto L;
  }
  else
  {
    p[1] = 0;
    L:
    q[0] = a;
    q[1] = b;
  }
}
'''
EDITS = [
    ("if (p[0] & 2)", "if (v & 2)"), ("p[1] = t;", "p[1] = v;"), ("goto L;", "p[3] = 1;"), ("goto L;", "goto L; goto L;"),
    ("  p[1] = 0;", "  if (p[4]) goto L;\n  p[1] = 0;"), ("  v = c;", "  v = 5;"), ("0xBF", "0x20"), ("0xFF", "0x80"), ("= c;", "= 0xFF;"),
    ("  v = c;\n", "  p[9] = 2;\n  v = c;\n"), ("L:", "default:"), ("L:", "M:"), ("  v = 7;\n", "  v = 7;\n  p[8] = 1;\n"),
    ("  v = 7;\n", "  v = 7;\n  p[8] = v;\n"), ("  v = 7;\n", "  v = 7;\n  return;\n"), ("s8", "u8"), ("  p[1] = 0;\n", "  p[1] = 0;\n  {\n"),
    ("  q[0] = v;\n", "  q[0] = v;\n  q[1] = v;\n"), ("v = 9;", "v == 9;"), ("int c = 0xFF;", "int c = 0377;"), ("0xBF", "0x7F"),
    ("    v = 9;\n    goto L;", "    q[2] = 1;\n    v = 9;\n    goto L;"), ("else\n", "else if (p[7])\n"),
]


def args(rng):
    src = rng.choice([A, B, C, D, A, B])
    if rng.random() < .15:
        src += A.replace("void f(", "void g(")
    src = mutate(rng, src, EDITS, rounds=(0, 1, 1, 2, 3))
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"join_initializer_sink_repairs.variants": args}
