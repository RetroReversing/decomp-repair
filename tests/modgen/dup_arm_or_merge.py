"""Generators for dup_arm_or_merge (tests/module_diff.py): nested-if spellings of an `||`, with staged locals and jumps."""
from . import common

NAMES = ["f", "func_80001000"]
CONDS = ["r & 1", "!(r & 1)", "page != 2", "page == 2", "a < b", "a >= b", "!a", "a", "(x > 3)", "!(a == b)", "a && b", "a ? b : c",
         "r & 2", "f(x) != 0", "v == 0 || w", "a != 0", "!!a", "a & b == c", "x->y > 0", "2"]
ARMS = ["x = 1;", "temp_v1 = vx;\n  x = temp_v1;", "y = 2; z = 3;", "call(a);", "x = 1; /* c */", "lbl: x = 2;", "case 3: x = 1;"]


def cond(rng):
    return rng.choice(CONDS)


def staged_inner(rng, ind, then, els, goto=None):
    """`temp = G; k = 2; if (temp != k) { then } else { els }`, sometimes with the staged locals kept elsewhere."""
    lines = []
    use_staged = rng.random() < .4
    if use_staged:
        lines.append(f"{ind}temp_v1 = {rng.choice(['page', 'g(x)', 'a + b', 'v++', 'p->q', '1'])};")
        if rng.random() < .6:
            lines.append(f"{ind}temp_v0 = 2;")
        test = rng.choice(["temp_v1 != temp_v0", "temp_v1 != 2", "temp_v1 == temp_v0", "!temp_v1", "temp_v1 > 1 && temp_v1 < 4"])
    else:
        test = cond(rng)
    if rng.random() < .5 and use_staged:
        test = test.replace("temp_v0", "2")
    body = f"{ind}if ({test}) {{\n{ind}  {then}\n"
    if goto:
        body += f"{ind}  goto {goto};\n"
    body += f"{ind}}}"
    if els is not None:
        body += f" else {{\n{ind}  {els}\n{ind}}}"
    lines.append(body)
    return "\n".join(lines)


def source(rng, name):
    arm = rng.choice(ARMS[:4])
    other = rng.choice(ARMS[:4])
    kind = rng.choice(["dup", "dup", "goto", "mixed", "dup2"])
    c1 = cond(rng)
    decls = "  s32 temp_v0;\n  s32 temp_v1;\n" + ("  s32 x;\n" if rng.random() < .3 else "")
    if rng.random() < .1:
        decls = decls.replace("  s32 temp_v1;\n", "")
    if kind == "dup":
        body = f"  if ({c1}) {{\n{staged_inner(rng, '    ', other, arm)}\n  }} else {{\n    {arm}\n  }}\n"
    elif kind == "dup2":
        body = f"  if ({c1}) {{\n    {arm}\n  }} else {{\n{staged_inner(rng, '    ', other, arm)}\n  }}\n"
    elif kind == "goto":
        body = (f"  if ({c1}) {{\n{staged_inner(rng, '    ', other, None, goto='block_end')}\n  }}\n  {arm}\nblock_end:\n  x >>= 1;\n")
        if rng.random() < .3:
            body = "  while (g) {\n" + body.replace("block_end:\n  x >>= 1;\n", "") + "  }\nblock_end:\n  x >>= 1;\n"
    else:
        a = f"  if (flag) {{\n  if ({c1}) {{\n{staged_inner(rng, '    ', other, arm)}\n  }} else {{ {arm} }}\n  }} else {{ {other} }}\n"
        b = f"  if ({cond(rng)}) {{\n{staged_inner(rng, '    ', other, None, goto='block_end')}\n  }}\n  {arm}\nblock_end:\n  x >>= 1;\n"
        body = a + b
    if rng.random() < .35:
        arm2 = rng.choice(ARMS[:4])
        body += f"  if ({cond(rng)}) {{\n{staged_inner(rng, '    ', arm2, rng.choice(ARMS[:4]))}\n  }} else {{\n    {arm2}\n  }}\n"
        if rng.random() < .5:
            body += f"  if ({cond(rng)}) {{\n{staged_inner(rng, '    ', arm2, None, goto='block_end')}\n  }}\n  {arm2}\nblock_end:\n  x >>= 1;\n"
    if rng.random() < .25:
        body = body.replace("\n  x = 1;", "\n  x = 1; temp_v1 = 0;", 1)
    if rng.random() < .15:
        body = "  switch (s) {\n  case 1:\n" + body + "  break;\n  }\n"
    return f"void {name}(s32 r)\n{{\n{decls}\n{body}}}\n"


def variants(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .97 else "zz"), name]


FUNCTIONS = {"dup_arm_or_merge.variants": variants}
