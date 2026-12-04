"""Generators for staged_store_first (tests/module_diff.py): `s = L + K; <locals>; L = s;` in m2c-layout loops."""
from .common import mutate

HEAD = """typedef struct Ring
{
  u32 head;
  u32 tail;
  u16 size;
  s8 flag;
} Ring;
"""
# (lvalue, local type of the same width)
LVALUES = [("p->head", "u32"), ("p->tail", "s32"), ("p->size", "u16"), ("p->flag", "u8"), ("(*(u32 *)(p + 0x10))", "u32"),
           ("(*(u16 *)(p + 4))", "s16"), ("p->head", "u16"), ("a[i].f", "u32"), ("q.head", "u32")]
DEFS = ["{l} + 0xA0", "{l} - 1", "p->tail + 2", "0x10", "{l}", "p->size * 2", "{l} * 2", "look(p)"]
GOOD = ["s2 = p->size;", "v1 = s1 - p->tail;", "s2 = 0x10;", "v1++;", "s2 = s1 + 4;", "v1 = s2 - 1;"]
BAD = ["v1 = s1 - p->head;", "s2 = look(p);", "p->tail = 0;", "if (s2)", "{", "step(p);", "s1 = 3;"]


def args(rng):
    l, ty = rng.choice(LVALUES)
    lines = ["s1 = " + rng.choice(DEFS).format(l=l) + ";"]
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(GOOD) if rng.random() < .85 else rng.choice(BAD))
    lines.append(f"{l if rng.random() < .95 else 'p->size'} = {'s1' if rng.random() < .93 else 's2'};")
    if rng.random() < .2:
        lines.insert(0, "step(p);")
    inner = "\n".join("    " + x for x in lines)
    decl = rng.choice([f"{ty} s1, v1;\n  {ty} s2;", f"{ty} s1;\n  {ty} v1, s2;", f"register {ty} s1;\n  {ty} v1, s2;", f"{ty} s1, v1, s2;"])
    if rng.random() < .1:
        decl = decl.replace(ty, rng.choice(["u8", "u16", "s32"]), 1)
    if rng.random() < .6:
        body = f"  {decl}\n  while (budget > 0)\n  {{\n{inner}\n    budget--;\n  }}\n"
    else:
        body = f"  {decl}\n{inner}\n"
    src = HEAD + "void drain(Ring *p, s32 budget)\n{\n" + body + "}\n"
    src = mutate(rng, src, [("u16 size;", "u32 size;"), ("  u32 head;\n", ""), ("s1, v1", "s1")], rounds=(0, 0, 0, 0, 1))
    header = rng.choice(["", "", "typedef struct Q { u32 head; u32 tail; s8 flag; u16 size; } Q;"])
    return [src, rng.choice(["drain"] * 30 + ["nope"]), header]


FUNCTIONS = {"staged_store_first.variants": args}
