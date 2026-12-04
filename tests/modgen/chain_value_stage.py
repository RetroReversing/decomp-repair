"""Generators for chain_value_stage (tests/module_diff.py)."""
FIELDS = ["r", "g", "b", "alpha", "x"]


def args(rng):
    lines = ["  s32 i;"] if rng.random() < .8 else []
    for _ in range(rng.randint(1, 3)):
        heads = "".join(f"obj->{f} = " for f in rng.sample(FIELDS[:3], rng.randint(0, 2)))
        last = rng.choice(["obj->b", "obj.b", "o->c->b", "obj->x"])
        op = rng.choice(["-", "+", "&", "|", "^", "*", "<<", ">>"])
        e = rng.choice(["2", "0x10", "3u", "i", "-1"])
        ind = rng.choice(["  ", "  ", "    "])
        lines.append(f"{ind}{heads}{last} {op}= {e};")
        nxt = rng.choice(["  if (obj->b < 0x20) {", "  if (obj->b < 0x20)", "  y = obj->b;", "  f(obj->b);", "  obj->b = 3;", "  z = obj->b->c;",
                          "  obj->b++;", "  if (obj->b < 0x20 && g()) {", "  return;", "  while (obj->b) {"])
        lines.append(nxt)
        if nxt.endswith("{"):
            lines += ["    i = 1;", "  }"]
    decls = ""
    if rng.random() < .9:
        decls = rng.choice(["struct Obj {\n  u8 r;\n  u8 g;\n  u8 b;\n  u16 alpha;\n  s32 x;\n};\n",
                            "struct Obj {\n  u8 r, g;\n  s16 b;\n};\nstruct P {\n  u32 b;\n};\n",
                            "struct Obj {\n  u8 r;\n  u8 g;\n  struct Q *b;\n};\n", "typedef struct {\n  unsigned char r;\n  unsigned char b;\n  int x;\n} Obj;\n"])
    if rng.random() < .1:
        lines.insert(0, "  s32 staged_value;")
    brace = "{" if rng.random() < .8 else "{"
    src = decls + "void handler(Obj *obj)\n" + brace + "\n" + "\n".join(lines) + "\n}\n"
    return [src, rng.choice(["handler"] * 15 + ["nope"])]


FUNCTIONS = {"chain_value_stage.variants": args}
