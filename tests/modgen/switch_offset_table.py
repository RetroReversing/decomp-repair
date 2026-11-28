"""Generators for switch_offset_table (tests/module_diff.py): a sparse switch whose labels fill the target's `addiu`/`sltiu` range."""


def args(rng):
    ind = rng.choice(["    ", "  "])
    low = rng.choice([1, 1, 2, 3, 0])
    count = rng.randint(2, 12)
    top = low + count - 1
    vals = {low, top} | {rng.randint(low, top) for _ in range(rng.randint(0, 4))}
    if rng.random() < .1:
        vals.add(top + 3)  # a label outside the range, not an alias
    vals = sorted(vals)
    expr = rng.choice(["x", "state", "p->mode", "foo(a)", "x - 3", "x - 0x3"] if rng.random() < .15 else ["x", "state", "p->mode", "foo(a)"])
    lines = []
    for v in vals:
        lit = f"0x{v:x}" if rng.random() < .2 else str(v)
        lines.append(f"{ind}case {lit}:\n{ind}    y = {v};\n{ind}    break;")
    body = "\n".join(lines)
    alias = f"{ind}case 0:\n" if rng.random() < .5 else ""
    default = f"{alias}{ind}default:\n{ind}    y = 0;\n{ind}    break;" if rng.random() < .93 else ""
    nested = f"{ind}case 20:\n{ind}    switch (z) {{ case 1: break; }}\n" if rng.random() < .05 else ""
    src = f"void f(s32 x) {{\n{ind}s32 y;\n{ind}switch ({expr}) {{\n{body}\n{nested}{default}\n{ind}}}\n}}\n"
    shown = count if rng.random() < .9 else count + 1
    num = f"0{shown}" if rng.random() < .01 else str(shown)
    pre = f"addiu $v1, $v0, -{low}\n" if low and rng.random() < .95 else ""
    asm = f"lw $v0, 0($a0)\n{pre}sltiu $v0, $v1, {num}\nbeqz $v0, .L1\n" if rng.random() < .95 else ""
    return [src, rng.choice(["f"] * 9 + ["g"]), asm]


FUNCTIONS = {"switch_offset_table.variants": args}
