"""Generators for collapsed_guard_inplace_step: a stepped copy used in one arm, with an identical-arm guard after it."""
from . import common


def generate(rng):
    cur, nxt = rng.choice([("cur", "next"), ("a", "b"), ("x", "x"), ("cur", "cur2")])
    op = rng.choice(["+", "-", "+"])
    num = rng.choice(["1", "2", "0x10", "3u", "1L"])
    pre = rng.choice(["", "  do { } while (0);\n"] * 4 + ["  while (n) {\n", "  for (;;) {\n", "  do {\n"])
    post = {"  while (n) {\n": "  }\n", "  for (;;) {\n": "  }\n", "  do {\n": "  } while (k);\n"}.get(pre, "")
    cond = rng.choice(["limit() > 3", "k", "(u16) k == 2"])
    arm_use = rng.choice([f"use({nxt} & 0xFFFF);"] * 3 + [f"use({nxt} & 0xFFFF);", f"if (((u16) {nxt}) >= 14) {{ {nxt} = 13; }}\n    use({nxt});", f"use({cur});", f"use({nxt}); use({cur});", "go();"])
    other = rng.choice(["use(limit());"] * 8 + [f"use({nxt});", f"note({cur});"])
    guard = rng.choice([f"if ({nxt}) {{ note(4, 1); }} else {{ note(4, 1); }}", f"if ({nxt}) {{ note(4, 1); }} else {{ note(5, 1); }}", ""])
    tail = rng.choice([""] * 8 + [f"use({nxt});", f"use({cur});", f"{cur} = 1;"])
    unbraced = rng.random() < .05
    arm = f"  if ({cond}) {{\n    {arm_use}\n  }} else {{\n    {other}\n  }}\n" if not unbraced else f"  {rng.choice(['else', 'x = 1;'])}\n  {{\n    {arm_use}\n  }}\n"
    src = f"void menu(void)\n{{\n  s32 {cur};\n  s32 {nxt};\n  {cur} = pick();\n{pre}  {nxt} = {cur} {op} {num};\n{arm}  {guard}\n{post}  {tail}\n}}\n"
    if rng.random() < .1:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["menu"] * 9 + ["zz"])]


FUNCTIONS = {"collapsed_guard_inplace_step.variants": generate}
