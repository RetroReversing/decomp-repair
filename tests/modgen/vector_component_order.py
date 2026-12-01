"""Generators for vector_component_order (tests/module_diff.py): three accumulator updates from a stack vector's components, and
spimdisasm-style rows (`/* rom vram word */ op`) that do them in an order of their own."""

REGS = ["s5", "s6", "fp", "s0", "s7"]


def listing(rows, rng):
    out = []
    for i, op in enumerate(rows):
        pad = rng.choice([f"/* {i*4:06X} {0x80000000+i*4:08X} 00000000 */ "] * 60 + ["", "# "])
        out.append(pad + op + rng.choice([""] * 12 + [" # x"]))
    return "\n".join(out) + rng.choice(["", "\n"])


def args(rng):
    regs = rng.sample(REGS, 3)
    ops = [rng.choice(["+"] * 4 + ["-"]) for _ in range(3)]
    stmts = [f"var_{regs[k]} {ops[k]}= vec[{k}];" for k in range(3)]
    order = [0, 1, 2]
    rng.shuffle(order)
    target = [0, 1, 2]
    rng.shuffle(target)
    if rng.random() < .05:
        target = order[:]
    body = []
    for k in order:
        if rng.random() < .08 and ops[k] == "+":
            body.append(f"var_{regs[k]} += height;")
        if rng.random() < .03:
            body.append("touch();")
        body.append(stmts[k])
    typ = rng.choice(["f32"] * 12 + ["float", "s32"])
    decls = "".join(f"    {typ} var_{r};\n" for r in regs)
    if rng.random() < .03:
        decls = decls.replace(f"{typ} var_{regs[0]};", f"{typ} var_{regs[0]};\n    {typ} var_{regs[0]};", 1) if False else decls.replace(f"{typ} var_{regs[0]}", f"volatile {typ} var_{regs[0]}")
    ext = rng.choice(["extern f32 height;\n"] * 10 + ["extern volatile f32 height;\n", "extern s32 height;\n", ""])
    arr = rng.choice([f"    {typ} vec[3];\n"] * 12 + ["    s32 vec[3];\n", "    f32 vec[4];\n"])
    call = rng.choice(["    fill(vec, 3);\n"] * 40 + ["    fill(&vec, 3);\n", "    keep(&var_fp);\n    fill(vec, 3);\n", "    other(vec, 3);\n"])
    src = f"{ext}void f(void) {{\n{arr}{decls}    var_{regs[0]} = var_{regs[1]} = var_{regs[2]} = 0.0f;\n{call}"
    src += "".join(f"    {b}\n" for b in body) + f"    emit(var_{regs[0]});\n}}\n"
    base = rng.choice([0x20] * 8 + [0x10, 0x30])
    rows = ["jal fill", f"addiu $a0, $sp, {hex(base)}"]
    fc = rng.choice(["$f0", "$f0", "$f2"])
    for k in target:
        rows += [f"lwc1 {fc}, {hex(base + 4 * k)}($sp)", f"mtc1 ${regs[k]}, $f16", f"{'add' if ops[k] == '+' else 'sub'}.s $f16, $f16, {fc}", f"mfc1 ${regs[k]}, $f16"]
    for _ in range(rng.choice([0] * 40 + [1, 2])):
        j = rng.randrange(2, len(rows))
        rows[j] = rng.choice(["nop", "b out", "mtc1 $zero, $f0", "add.s $f16, $f16, $f0", rows[j].replace("$f16", "$f18"), rows[j].replace("$s5", "$s6"), rows[j].replace("0x2", "0x1")])
    if rng.random() < .03:
        rows = rows[:rng.randrange(len(rows))]
    if rng.random() < .03:
        rows = ["jal fill2" if r == "jal fill" else r for r in rows]
    asm = listing(rows, rng)
    if rng.random() < .05:
        asm = ""
    elif rng.random() < .03:
        asm = asm.replace("add.s", "adds").replace("sub.s", "subs")
    if rng.random() < .25:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 60 + ["z"]), asm]


FUNCTIONS = {"vector_component_order.variants": args}
