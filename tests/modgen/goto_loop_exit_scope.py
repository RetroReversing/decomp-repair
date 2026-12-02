"""Generators for goto_loop_exit_scope (tests/module_diff.py): m2c table scans written as a label, an `if` and a backward goto."""


def scan(rng, n, ptr, idx):
    cond = rng.choice([f"((u16) (*({ptr}--))) >= q", f"((u16) inline_fn(*({ptr}--))) >= q", f"*{ptr}-- >= q", f"*({ptr}++) < q", f"*{ptr}-- >= *({ptr}--)",
                       f"{ptr}[0] >= q", f"*(  {ptr}  ++  ) > q", f"*({ptr}--) >= {ptr}"])
    ind = rng.choice(["    ", "  ", "\t", ""])
    label = f"loop_{n}"
    step = rng.choice([f"{idx} = {idx} - 1;", f"{idx} -= 1;", f"{idx}++;"])
    goto = rng.choice([f"goto {label};"] * 8 + ["goto other;", f"goto  {label} ;"])
    kind = rng.random()
    if kind < .2:
        body = (f"{ind}if (k || a) {{\n{ind}  {step}\n{ind}  {goto}\n{ind}}} else {{\n{ind}  {step}\n{ind}  {goto}\n{ind}}}\n")
        if rng.random() < .3:
            body = body.replace("k || a", rng.choice(["k++", "f(k)", "k = 1", "a == k", "k"]))
        if rng.random() < .2:
            body = body.replace(f"{ind}  {step}\n{ind}  {goto}\n{ind}}} else", f"{ind}  {idx} -= 2;\n{ind}  {goto}\n{ind}}} else", 1)
    else:
        body = f"{ind}{step}\n{ind}{goto}\n"
    text = f"{ind}{label}:\n{ind}if ({cond}) {{\n{body}{ind}}}"
    if rng.random() < .1:
        text += " else { q = 0; }"
    if rng.random() < .1:
        text = f"{ind}do {{\n" + text + f"\n{ind}}} while (0);"
    pre = f"{ind}{ptr} = (u16 *) (((char *) a) + 0x16);\n"
    post = rng.choice([f"{ind}*(s16 *) a = {idx};\n", f"{ind}*(s16 *) a = *{ptr};\n", f"{ind}{ptr} = r;\n", f"{ind}{ptr} = r + *{ptr};\n", ""])
    return pre + text + "\n" + post


def args(rng):
    name = rng.choice(["f"] * 12 + ["A::f"])
    scans = []
    ptrs = [("p", "i"), ("r", "j"), ("s", "m")]
    for n, (ptr, idx) in enumerate(ptrs[:rng.randint(1, 3)], 1):
        scans.append(scan(rng, n, ptr, idx))
    arms = "  } else {\n".join("  if (q < 5) {\n" + s if n == 0 else s for n, s in enumerate(scans)) if len(scans) > 1 else scans[0]
    src = "s32 f(void *a, u32 q) {\n  u16 *p;\n  u16 *r;\n  u16 *s;\n  s32 i;\n  s32 j;\n  s32 m;\n  s32 k;\n" + arms
    if len(scans) > 1:
        src += "  }\n"
    if rng.random() < .15:
        src = src.replace("\n  return 0;", "")
        src += "  if (q == 7) goto loop_1;\n"
    src += "  return 0;\n}\n"
    if rng.random() < .05:
        src = src.replace("loop_1:", "/* loop_1: */")
    return [src, name if rng.random() < .96 else "g"]


FUNCTIONS = {"goto_loop_exit_scope.variants": args}
