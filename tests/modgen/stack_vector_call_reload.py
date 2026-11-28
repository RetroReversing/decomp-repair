"""Generators for stack_vector_call_reload (tests/module_diff.py): an m2c frame overlay, two calls on its first member, three
subtractions stored through a pointer, and the disassembly of the two calls and the loads between."""


def args(rng):
    base = rng.choice([0x20, 0x30, 0x4C, 0x58])
    ok = rng.random() < .8
    names = [f"view_sp{base + 4 * i:X}" for i in range(3)]
    if not ok and rng.random() < .3:
        names[1] = f"view_sp{base + 8:X}"
    pads = ["", "unsigned char pad[4]; ", "unsigned char pad[8]; "]
    if rng.random() < .1:
        pads[1] = ""
    members = "".join(f"struct {{ {pads[i]}f32 value; }} {n};" for i, n in enumerate(names))
    field = [f"m2c_initial_frame.{n}.value" for n in names]
    callee = rng.choice(["func_8001", "func_8001", "func_8002"])
    a2 = rng.choice(["a1", "&x", "0"])
    c1 = f"{callee}({a2}, &{field[0]});" if rng.random() < .9 else f"{callee}(&{field[0]}, {a2});"
    c2 = c1 if rng.random() < .9 else c1.replace("a1", "a3")
    dest = rng.choice(["p", "p", "q"])
    stores = "".join(f"M2C_FIELD({dest if (i != 2 or rng.random() < .9) else 'r'}, f32 *, {4 * i}) = (f32) ({field[i]} - {field[i]});" for i in range(3))
    if rng.random() < .05:
        stores += "x = 1;"
    body = f"union {{ unsigned char bytes[64]; {members} }} m2c_initial_frame; {c1} {c2} {stores}"
    if rng.random() < .03:
        body = body.replace("bytes[64]", "bytes[x]")
    src = f"void f(void) {{\n    {body}\n}}\n"
    arg = 1 if c1.startswith(f"{callee}({a2}") else 0
    # the listing: jal, delay, ..., second call with its loads before and the three subtract/store triples after
    regs = ["$fs0", "$fs1", "$fs2"] if rng.random() < .85 else ["$fs0", "$fs0", "$f4"]
    def ins(i, t):
        return f"/* {i:X} {0x80000000 + 4 * i:X} 00000000 */  {t}"
    lines = []
    def add(t):
        lines.append(ins(len(lines), t))
    off = base if rng.random() < .9 else base + 4
    add(f"addiu $a{arg}, $sp, 0x{off:X}")
    add(f"jal {callee}")
    add("nop")
    for _ in range(rng.randint(0, 3)):
        add(rng.choice(["move $a0, $s0", "addiu $a1, $zero, 1", "nop", "beqz $v0, .L1"]))
    add(f"addiu $a{arg}, $sp, 0x{off:X}")
    for i in range(3):
        add(f"lwc1 {regs[i]}, 0x{base + 4 * i + (rng.random() < .03) * 4:X}($sp)")
    add(f"jal {callee if rng.random() < .95 else 'func_9'}")
    add("nop")
    for i in range(3):
        lo = ["$f0", "$f2", "$f4"][i] if rng.random() < .95 else regs[i]
        add(f"lwc1 {lo}, 0x{base + 4 * i:X}($sp)")
        add(f"sub.s {regs[i]}, {regs[i]}, {lo}")
        add(f"swc1 {regs[i]}, {4 * i}($s{rng.choice(['1', '1', '1', '2'])})")
    if rng.random() < .3:
        lines = lines[:-rng.randint(1, 3)]
    return [src, "f", "\n".join(lines) + "\n"]


FUNCTIONS = {"stack_vector_call_reload.variants": args}
