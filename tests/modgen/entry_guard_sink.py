"""Generators for entry_guard_sink (tests/module_diff.py): a record walk with an entry guard on a pointer parameter."""
import random

BODIES = ["""  struct { s16 rot[3]; u8 mats[0x900]; } local;
  s32 count;
  s16 *cur;
  void *in;
  void *out;
  count = 0; in = src;
  {
    u8 *base = local.mats;
    if ((*list) CMP 0)
    {
      cur = list; out = dst;
      again:
      {
        s32 index = *cur;
 do { use(&local.rot[0], base + index * 48, *(s32 *) in); cur += 16; in += 4; out += 12; count++; if (*cur >= 0) { goto again; } } while (0);
      }
    }
  }
""", """  s32 count;
  void *in;
  count = 0; in = src;
  if (list->len CMP 4) {
    s32 index = list->first;
    do { use(index); count++; } while (count < 3);
  }
""", """  void *in = src;
  void *out;
  out = dst;
  if (*list CMP n) {
    in2 = in; out2 = &dst;
    other(in2);
  }
""", """  s32 k;
  if (list->count CMP 0x10) {
    k = 1;
  } else {
    k = 2;
  }
""", """  foo();
  if (*list CMP 0) { x = 1; }
""", """  s32 t;
  t = flag;
  if (list->kind CMP flag) { t = *src; s32 q = src->f; do { x(t); } while (0); }
"""]
HEADS = ["void walk(s16 *list, void *src, void *dst, s32 flag)", "void walk(const s16 *list, void *src, void *dst, s32 flag)",
         "void walk(Rec *list, u8 *src, void *dst, s32 flag)", "void walk(s32 flag, struct Foo *list, u8 *src, void *dst)",
         "void walk(void)", "void walk(void *list, void *src)", "void walk(unsigned short *list, void *src, void *dst, s32 flag)"]


def variants(rng):
    body = rng.choice(BODIES[:3] * 2 + BODIES).replace("CMP", rng.choice([">=", "<", "==", "!=", ">"]))
    if rng.random() < .1:
        body = body.replace("{\n", "{ while (1) { } \n", 1)
    head = rng.choice(HEADS[:4] * 3 + HEADS)
    pre = rng.choice(["", "", "int g;\n", "/* c */\n"])
    src = f"{pre}{head}\n{{\n{body}}}\n"
    if rng.random() < .1:
        src = src.replace("{\n  s", "{\n  s", 1).replace("}\n", "} else { z = 0; }\n", 1) if rng.random() < .5 else src
    return [src, "walk" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"entry_guard_sink.variants": variants}
