"""Generators for narrow_bool_shapes (tests/module_diff.py): a narrow-parameter inline helper and `t = x == 0; u = y == 0; if (u & t)` pairs."""

HELPER = ["inline static Slot *slot_at(u16 arg0, int arg1, unsigned int arg2)\n{\n  return (Slot *) ((arg0 * arg1) + arg2);\n}\n",
          "static inline int pick(short a, int b)\n{\n  return a + b;\n}\n",
          "static inline int plain(int a, int b)\n{\n  return a * b;\n}\n",
          "static inline int self(u8 a)\n{\n  return self(a) + 1;\n}\n",
          "static inline int bad(u8 a, int)\n{\n  return a;\n}\n", ""]
CALLS = ["e = slot_at((u16) i, sizeof(*base), (unsigned int) base);", "e = slot_at(i, 4, base + 1);", "e = pick(i, mask & 3);", "e = plain(i, 2);",
         "e = pick(f(i, 1), 2);", "x = pick(i);", "e = other(i);", "e = slot_at(i, sizeof(*base), (u32) base) ;"]
TESTS = ["((u16) t3) & t2", "t3 & t2", "t2 & t3", "(t2) & ((u8) t3)", "t3 && t2", "t3 & t2 & t3", "t2 | t3", "t3 & u"]
TEMPS = ["t2 = (mask & e->flags) != 0;", "t2 = x == 0;", "t2 = t2 == 0;", "t2 = f(x) == 0;", "t2 = mask <= 3;", "t2 = x;"]
TEMPS2 = ["t3 = bonus == 0;", "t3 = y != 1;", "t3 = check(bonus) == 0;", "t3 = t2 == 0;", "t3 = z >= 2;"]


def args(rng):
    name = rng.choice(["run"] * 9 + ["Foo::bar"])
    lead = rng.choice(["  ", "\t", "    "])
    stmts = []
    if rng.random() < .8:
        stmts.append(rng.choice(CALLS))
    if rng.random() < .9:
        stmts.append(rng.choice(TEMPS))
        if rng.random() < .3:
            stmts.append(rng.choice(TEMPS))
        stmts.append(rng.choice(TEMPS2))
        stmts.append(f"if ({rng.choice(TESTS)}) {{\n{lead}  continue;\n{lead}}}")
    if rng.random() < .3:
        stmts.append(rng.choice(["i += t3;", "i++;", "t3 = 0;", "j = t2;", "i = t2 + 1;"]))
    body = "".join(f"{lead}{x}\n" for x in stmts)
    decl = "".join(f"  {t};\n" for t in rng.sample(["s32 i = 0", "s32 t2", "s32 t3", "Slot *e", "int x", "u16 t2"], rng.randint(2, 5)))
    if rng.random() < .05:
        body += "  __asm__(\"nop\");\n"
    helper = rng.choice(HELPER)
    src = f"typedef unsigned short u16;\n{helper}\nvoid {name}(Slot *base, s32 mask, s32 bonus)\n{{\n{decl}  do {{\n{body}  }} while (base[i].idx != -1);\n}}\n"
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"narrow_bool_shapes.variants": args}
