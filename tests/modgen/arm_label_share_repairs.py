"""Generators for arm_label_share_repairs (tests/module_diff.py): an arm repeating a labelled statement."""

STATEMENTS = ["x = 1;", "func(a, b);", "y  =  x + 2;", "gCount++;", "show(0, gMessage);", "z = a ? 1 : 2;", "return;", "goto out;"]


def arm(rng, stmt, other):
    inner = rng.choice([stmt, stmt, stmt, "  " + stmt.replace(" ", "  ") + " ", other])
    return "{ " + inner + " }" if rng.random() < .7 else "{\n    " + inner + "\n  }"


def args(rng):
    stmt = rng.choice(STATEMENTS[:6] + STATEMENTS[:3])
    other = rng.choice(STATEMENTS)
    label = rng.choice(["join", "L1", "L1", "join", "case", "else", "common", "handler"])
    cond = rng.choice(["a", "a > 0", "a && b"])
    lab = f"{label}: {stmt}" if rng.random() < .9 else f"{label}:\n    {stmt}"
    holder = "{\n    b = 1;\n    " + lab + "\n  }"
    if rng.random() < .1:
        holder = "{\n    " + lab + "\n    b = 2;\n  }"
    shape = rng.random()
    a = arm(rng, stmt, other)
    if shape < .35:
        parts = [f"  if ({cond}) {holder} else {a}"]
    elif shape < .7:
        parts = [f"  if ({cond}) {a} else {holder}"]
    elif shape < .8:
        parts = [f"  if ({cond}) {holder} else if (b) {a}"]
    elif shape < .9:
        parts = [f"  while (b) {{\n  if ({cond}) {holder} else {a}\n  }}"]
    else:
        parts = [f"  if ({cond}) {a}", f"  if (b) {holder}"]
    if rng.random() < .5:
        parts.append("  b = 5;")
    pre = "#include <x>\n" if rng.random() < .02 else ""
    asm = "  asm(\"nop\");\n" if rng.random() < .03 else ""
    src = pre + "void handler(s32 a, s32 b)\n{\n" + asm + "\n".join(parts) + "\n}\n"
    return [src, rng.choice(["handler"] * 20 + ["nope"])]


FUNCTIONS = {"arm_label_share_repairs.variants": args}
