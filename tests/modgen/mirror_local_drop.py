"""Generators for mirror_local_drop (tests/module_diff.py): a list walk written with a cursor and a mirror copy (shape of tests/test_mirror_local_drop.py)."""


def args(rng):
    node_t = rng.choice(["u16", "u16", "u16", "u32", "s32", "u8"])
    at_t = rng.choice(["s32", "s32", "u32", "u16", "u8", "int"])
    copy = rng.choice(["at = node;"] * 4 + ["at = node & 0xFFFF;", "at = (u16) node;", "at = node + 1;", "at = other;", "at = node & 0xFF;"])
    after = rng.choice([copy] * 5 + ["", "at++;", "at += 1;", "x = &at;"])
    extra_decl = rng.choice(["", "", "  s32 other;\n", "  s32 at;\n"])
    cond = rng.choice(["T[at].next != 0xFFFF", "T[node].next != 0xFFFF", "T[at].next  !=  0xFFFF", "go"])
    gcond = rng.choice([cond, cond, "T[node].next != 0xFFFF", "T[at].next != 0xFFFF"])
    pre = rng.choice(["  at = node;\n", "  at = node;\n", "", "  at = node & 0xFFFF;\n"])
    swap = rng.random() < .15
    body = ("      node = T[at].next;\n      " + after + "\n      count++;\n") if not swap else ("      count++;\n      " + after + "\n      node = T[at].next;\n")
    loop = f"  if ({gcond})\n  {{\n    do\n    {{\n{body}    }}\n    while ({cond});\n  }}\n"
    if rng.random() < .1:
        loop = loop.replace("  {\n    do", "  {\n    do", 1).replace("  }\n", "  }\n  y = at;\n", 1)
    src = f"s32 walk({node_t} node)\n{{\n  {at_t} at;\n  s32 count;\n{extra_decl}\n  count = 1;\n{pre}{loop}  return count + node;\n}}\n"
    if rng.random() < .08:
        src = src.replace("count = 1;", "count = 1;\n  node = 3;")
    return [src, rng.choice(["walk"] * 20 + ["nope"])]


FUNCTIONS = {"mirror_local_drop.variants": args}
