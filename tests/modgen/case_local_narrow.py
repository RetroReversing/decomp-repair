"""Generators for case_local_narrow: a switch whose cases use word locals as bytes or halfwords."""

CASE1 = ["      sum = v[0x2E] + G;\n      t = sum;\n      if (t < 0)\n      {\n        sum = 0;\n      }\n      link(v, sum & 0xFF);\n      break;\n",
         "      sum = v[1] + G;\n      u = sum;\n      link(v, sum & 0xFFFF);\n      break;\n",
         "      sum = v[1];\n      link(v, (u8) sum);\n      break;\n",
         "      sum = v[1];\n      link(v, sum);\n      break;\n",
         "      sum = v[1];\n      link(v, sum & 0x1FFFF);\n      break;\n",
         "      sum = v[1];\n      link(v, sum & 0377);\n      break;\n",
         "      sum = v[1];\n      link(v, sum & 255);\n      break;\n",
         "      sum = v[1];\n      link(v, ((s16) (sum)));\n      break;\n",
         "      sum = v[1];\n      if (sum == 2) {\n        go();\n      }\n      break;\n",
         "      sum = v[1];\n      link(v, sum & 0xFF);\n"]
CASE2 = ["      slot = ((u32) W) >> 8;\n      v[((slot & 0xFF) * 0xC)] = 0;\n      break;\n",
         "      slot = ((u32) W) >> 8;\n      t = slot;\n      break;\n",
         "      slot = W;\n      v[slot] = 0;\n      break;\n",
         "      sum = 1;\n      v[((slot & 0xFF) * 0xC)] = 0;\n      break;\n",
         "      slot = ((u32) W) >> 8;\n      v[(slot & 0xff)] = 0;\n      break;\n"]


def args(rng):
    decls = ["  s32 sum;\n", "  u32 slot;\n", "  register s16 t;\n", "  u8 u;\n", "  int sum;\n", "  unsigned slot;\n", "  long k;\n"]
    d = "".join(x for x in decls if rng.random() < .8)
    if "sum" not in d:
        d += "  s32 sum;\n"
    if "slot" not in d:
        d += "  u32 slot;\n"
    if "  register s16 t;\n" not in d and rng.random() < .8:
        d += "  register s16 t;\n"
    if rng.random() < .8:
        d += "  u8 u;\n"
    cases = f"    case {rng.choice([1, 0x37, 'A'])}:\n" + rng.choice(CASE1) + "\n"
    if rng.random() < .9:
        cases += f"    {rng.choice(['case 2:', 'default:', 'case 3 :'])}\n" + rng.choice(CASE2) + "\n"
    if rng.random() < .3:
        cases += "    case 9:\n      go();\n      break;\n"
    pre = rng.choice(["", "", "// c\n"])
    src = f"{pre}void f(u8 *v, s32 op)\n{{\n{d}  switch (op)\n  {{\n{cases}  }}\n}}\n"
    return [src, "f" if rng.random() < .96 else "g", rng.choice(["", "", "typedef int s32;"])]


FUNCTIONS = {"case_local_narrow.variants": args}
