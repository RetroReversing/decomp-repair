"""Generators for field_rmw_bitfield (tests/module_diff.py): functions of m2c's mask-and-shift word updates (multiply form,
two-locals form, the top-bit form, the join of arms that set locals) with random fields, constants and offsets, plus
mutations (wrong mask, wide constants, overlapping fields, calls between the load and the store, suffixed offsets)."""
from modgen.common import mutate

HEAD = "typedef unsigned int u32;\n"


def acc(off, spelling):
    if spelling == 0:
        return f"*((u32 *) (((char *) p) + {off}))"
    if spelling == 1:
        return f"*(u32 *)((char *)p + {off})"
    return f"*((s32 *) (((char *) p) + {off}))"


def one_update(rng, off, var, tmp, n):
    bits = rng.choice([1, 3, 6, 9, 14, 8, 2])
    shift = rng.choice([0, 2, 5, 11, 17, 32 - bits, 32 - bits])
    shift = max(0, min(shift, 32 - bits))
    const = rng.randint(1, (1 << bits) - 1)
    mask = (~(((1 << bits) - 1) << shift)) & 0xFFFFFFFF
    sp = rng.choice([0, 0, 1, 2])
    width = (1 << bits) - 1
    top = shift + bits == 32
    form = rng.choice(["mul", "locals", "plain"])
    lines = [f"  {tmp} = {acc(off, sp)};"]
    if rng.random() < .1:
        lines.insert(0, "  g(p);")
    if rng.random() < .08:
        lines.append("  y = 1;")
    wtxt = hex(width)
    if form == "mul" and shift and rng.random() < .8 and (1 << shift) > 0:
        value = f"({tmp} & {hex(mask)}) | (((({tmp} >> {shift}) & {wtxt}) | {hex(const)}) * {1 << shift})"
        lines.append(f"  {acc(off, sp)} = (u32) ({value});")
    elif form == "locals":
        lines.append(f"  a = {tmp} & {hex(mask)};")
        lines.append(f"  b = ((({tmp} >> {shift}) & {wtxt}) | {hex(const)});" if not top else f"  b = (({tmp} >> {shift}) | {hex(const)});")
        lines.append(f"  {acc(off, sp)} = (u32) (a | (b << {shift}));")
    else:
        inner = f"((({tmp} >> {shift}) & {wtxt}) | {hex(const)})" if not top else f"(({tmp} >> {shift}) | {hex(const)})"
        lines.append(f"  {acc(off, sp)} = (u32) (({tmp} & {hex(mask)}) | ({inner} << {shift}));")
    return lines


def plain_source(rng):
    offs = rng.sample([0x58, 0x5C, 0x60, 8, 12], rng.randint(1, 3))
    body = []
    for off in offs:
        for _ in range(rng.choice([1, 1, 2])):
            body += one_update(rng, hex(off), "t", "t", 0)
    return HEAD + "void f(void *p)\n{\n  u32 t;\n  u32 a;\n  u32 b;\n  s32 y;\n" + "\n".join(body) + "\n}\n"


JOIN = '''typedef unsigned int u32;
void f(int sel, void *p)
{
  u32 t;
  u32 keep;
  u32 add;
  switch (sel)
  {
    case 1:
      t = (u32) (*((s32 *) (((char *) p) + 0x58)));
      keep = t & 0xFFFF0003;
      add = ((t >> 2) & 0x3FFF) | 0x200;
      goto join;

    case 2:
      g(p);
      t = (u32) (*((s32 *) (((char *) p) + 0x58)));
      keep = t & 0xFFFF0003;
      add = ((t >> 2) & 0x3FFF) | 0x40;
      goto join;

    case 3:
      t = (u32) (*((s32 *) (((char *) p) + 0x58)));
      keep = t & 0xFFFF0003;
      add = ((t >> 2) & 0x3FFF) | 0x10;
      join:
      *((s32 *) (((char *) p) + 0x58)) = (s32) (keep | (add * 4));
      goto after;

    case 4:
      after:
      h(p);
      return;
  }
}
'''
EDITS = [("add = ((t >> 2) & 0x3FFF) | 0x40;", "add = 5;"), ("0xFFFF0003", "0xFFFF0007"), ("| 0x10;", "| 0x10000;"), ("0x58", "0x59"), ("0x58)", "0x58L)"),
         ("0x58)", "010)"), ("goto join;", "goto elsewhere;"), ("add * 4", "add * 3"), ("add * 4", "add << 2"), ("keep = t & 0xFFFF0003;", "keep = t & 0xFFFF0003; add = add;"),
         ("case 4:\n      after:", "case 4:\n      after:\n      t = 2;"), ("join:", "join:\n      g(1);"), ("h(p);", "h(t);"), ("t = (u32) (*", "t = ((*"),
         ("      g(p);\n", "      g(p);\n      t = t | 1;\n")]
PLAIN_EDITS = [("0xFFFF0003", "0xFFFF0007"), ("& 0x", "& 0x0"), ("u32 t;", "u32 t;\n  u32 b2;"), ("  y = 1;", "  y++;"), ("u32 a;", "u32 a2;"), ("(u32) (", "(u32) ((("),
               ("| 0x", "| 0x1000000"), ("typedef", "#define X 1\ntypedef"), ("f(void", "f(char")]


def args(rng):
    if rng.random() < .3:
        return [mutate(rng, JOIN, EDITS, rounds=(0, 0, 1, 1, 2)), "f"]
    src = plain_source(rng)
    src = mutate(rng, src, PLAIN_EDITS, rounds=(0, 0, 0, 1))
    if rng.random() < .1:
        src = src.replace("0x", "0X", 3)
    if rng.random() < .05:  # two overlapping fields in one word
        src = src.replace("  y = 1;", "")
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"field_rmw_bitfield.variants": args}
