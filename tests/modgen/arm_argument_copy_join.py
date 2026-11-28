"""Generators for arm_argument_copy_join (tests/module_diff.py): a switch, a masked s16 store and a call on a pointer."""


def arm(rng, label, ptr, other):
    stores = rng.choice([f"*{ptr} = {rng.randint(1, 9)};"] * 6 + [f"{ptr}->x = {rng.randint(1, 9)};", f"*{other} = 2;", f"*{ptr} = 1; *{ptr} = 2;"])
    jump = rng.choice(["break;"] * 60 + ["return;", "goto out;", "break; break;"])
    sep = rng.choice(["\n    ", " "])
    return f"  {label}\n    {stores}{sep}{jump}\n"


def args(rng):
    ptr = rng.choice(["temp_s2", "p"])
    other = "q"
    n = rng.randint(2, 6) if rng.random() < .93 else rng.randint(1, 8)
    labels = [f"case {i}:" for i in range(n)]
    if rng.random() < .04:
        labels[-1] = "default:"
    arms = "".join(arm(rng, l, ptr, other) for l in labels)
    switch = f"  switch (sel)\n  {{\n{arms}  }}\n"
    window = rng.choice(["", "", "", "", "  x = 1;\n", "  g();\n", "  if (x) {}\n"])
    store = rng.choice([
        "  *(s16 *)(base + 4) = (s16) (v & 0xFFF);",
        "  *(u16 *)(base + 4) = (v & 0xFF);",
        "  (*(s16 *)base) = (v & 0xFFF);",
        "  *(s16 *)(base + 4) = v;",
    ])
    nstore = rng.choice([1] * 12 + [2, 0])
    stores = (store + "\n") * nstore
    call = rng.choice([f"  func({ptr}, 1, 2);", f"  func({ptr});"] * 6 + ["  func(other, 1);", f"  func({ptr} + 1, 2);"])
    decl = rng.choice([f"  u8 *{ptr};\n", f"  struct S **{ptr};\n", f"  unsigned char  *  {ptr};\n"] * 4 + [f"  s32 {ptr};\n"])
    src = "void handler(s32 sel, s32 v, char *base, u8 *q)\n{\n" + decl + "  s32 x;\n\n" + switch + window + stores + call + "\n}\n"
    if rng.random() < .05:
        src = src.replace("sel", "arg_copy", 1)
    return [src, rng.choice(["handler"] * 20 + ["nope"])]


FUNCTIONS = {"arm_argument_copy_join.variants": args}
