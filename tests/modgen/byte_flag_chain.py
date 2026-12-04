"""Generators for byte_flag_chain (tests/module_diff.py): a flag byte updated through a temporary, a word read as `(u16)`, a reused scratch."""
from .common import mutate

HEADER = """typedef unsigned char u8;
typedef unsigned short u16;
typedef signed int s32;
typedef struct { u8 first; u8 pad[3]; } Bonus;
typedef struct { u8 a; u8 b; } Out;
extern Bonus bonus_table[];
"""

SOURCE = """void update(Out *out, s32 idx, s32 on, s32 n)
{
  u8 v;
  int bonus;
  s32 s1;
  s32 t2;
  s32 one;
  s1 = 0;
  bonus = 0;
  if (n) {
    bonus = bonus_table[n].first;
  }
  s1 = (u16) bonus != 0;
  v = out[idx].a;
  if (on) v |= 8;
  if (on) one = 1; else if (!on) one = 1; else one = 0;
  out[(unsigned long long) idx].a = v;
  if (!one) return;
  v = out[idx].b;
  s1 = (v >> 2) & 1; t2 = s1 ^ ((v >> 3) & 1);
  out[idx].b = t2;
}
"""

EDITS = [
    ("if (!one) return;", "if (!one) return;\n  out[1].b = v;"), ("  if (on) one = 1; else if (!on) one = 1; else one = 0;", "  one = out[idx].a;"),
    ("bonus = bonus_table[n].first;", "bonus = n * 1000;"), ("bonus = bonus_table[n].first;", "bonus = 0377;"),
    ("bonus = bonus_table[n].first;", "bonus = 0x7FFF;"), ("bonus = bonus_table[n].first;", "bonus = (u8) n;"),
    ("bonus = bonus_table[n].first;", "bonus = bonus_table[n].pad;"), ("bonus = bonus_table[n].first;", "bonus += 1;"),
    ("  out[idx].b = t2;", "  out[idx].b = t2;\n  out[0].a = 3;\n  out[1].a = s1;"), ("if (on) v |= 8;", "if (on) { v |= 0x10; }"),
    ("if (on) v |= 8;", "if (on + 1) v |= 8;"), ("if (on) v |= 8;", "if (f(on)) v |= 8;"), ("v = out[idx].a;", "v = *p;"),
    ("  out[(unsigned long long) idx].a = v;", "  out[idx].b = v;"), ("  s1 = (u16) bonus != 0;", "  s1 = (u16) bonus != 0;\n  g(&bonus);"),
    ("  s1 = (u16) bonus != 0;", "  s1 = bonus;"), ("  s32 t2;\n", "  s32 t2;\n  s32 s1_web;\n"), ("  int bonus;", "  s32 bonus;"),
    ("  int bonus;", "  s16 bonus;"), ("  u8 v;\n", ""), ("  if (on) one = 1;", "  if (on) goto x; one = 1;"), ("  out[idx].b = t2;", "  out[idx].b = t2 + s1;"),
    ("s1 = (v >> 2) & 1; t2", "s1 = (v >> 2) & 1;\n  t2"), ("  s1 = 0;\n", ""), ("  s1 = 0;\n  bonus = 0;", "  s1 = 0;\n  bonus = 0;\n  asm(\"nop\");"),
    ("  v = out[idx].b;", "  v = out[idx].b;\n  if (n) v |= 4;\n  out[idx].b = v;"),
]
HEADERS = [HEADER] * 8 + ["", "typedef struct { u8 first; } Bonus;\n", HEADER.replace("u8 first", "s32 first"), "#define X 1\n"]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, rng.choice(["update"] * 20 + ["nope"]), rng.choice(HEADERS)]


FUNCTIONS = {"byte_flag_chain.variants": args}
