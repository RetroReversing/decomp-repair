"""Generators for absent_call_drop (tests/module_diff.py): calls the target's asm never makes."""

CALLEES = ["func_80001234", "osPfsFreeBlocks", "helper", "func_8000ABCD", "abs", "if", "Macro", "other_fn"]


def stmt(rng, callee, result):
    args = rng.choice(["", "a", "a, b", "x++", "y = 1", "g(a)", "(a + 1)", "func_80001234(0)"])
    k = rng.random()
    if k < .3:
        return f"  {callee}({args});"
    if k < .5:
        return f"  return {callee}({args});"
    if k < .6:
        return f"  return (s32) {callee}({args});"
    if k < .8:
        return f"  {result} = {callee}({args});"
    if k < .9:
        return f"  {result} = (s32) {callee}({args});"
    return f"  {result} = {callee}({args}) + 1;"


def args(rng):
    used = rng.sample(CALLEES, rng.randint(1, 3))
    lines = []
    for c in used:
        for _ in range(rng.randint(1, 2)):
            lines.append(stmt(rng, c, "r"))
    tail = rng.choice(["", "", "  return r;\n", "  if (a) {\n    return r;\n  }\n"])
    lines.insert(rng.randint(0, len(lines)), "  r = 0;") if rng.random() < .5 else None
    if rng.random() < .3:
        lines = ["  if (a) {"] + ["  " + l for l in lines[:2]] + ["  }"] + lines[2:]
    if rng.random() < .3:
        lines = ["  while (b) {"] + ["  " + l for l in lines[:2]] + ["  }"] + lines[2:]
    body = "\n".join(lines) + "\n" + tail
    protos = ""
    for c in used:
        if rng.random() < .75:
            protos += rng.choice([f"s32 {c}(s32 a);\n", f"void {c}();\n", f"extern u8 *{c}(u8 *p, s32 n);\n"])
    header = ""
    if rng.random() < .3:
        header = protos
        protos = ""
    if rng.random() < .1:
        protos += f"#define {rng.choice(used)}(x) 0\n"
    src = protos + "s32 handler(s32 a, s32 b)\n{\n  s32 r;\n" + body + "}\n"
    asm = []
    for i in range(rng.randint(0, 3)):
        asm.append(f"jal {rng.choice(['func_80009999', 'osOther', 'helper', 'osPfsFreeBlocks'])}")
        asm.append("nop")
    if rng.random() < .85:
        asm.append("jal func_80008888")
    if rng.random() < .1:
        asm.append(f"lui $a0, %hi({rng.choice(used)})")
    return [src, rng.choice(["handler"] * 20 + ["nope"]), "\n".join(asm) if rng.random() < .96 else "", header]


FUNCTIONS = {"absent_call_drop.variants": args}
