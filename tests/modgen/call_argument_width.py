"""Generators for call_argument_width (tests/module_diff.py): word locals passed to calls the target masks or sign-extends."""

MASKS = ["andi $a{n}, $s1, 0xff", "andi $a{n},$s2,0xFFFF", "andi $a{n}, $v0, 255", "andi $a{n}, $t0, 65535", "sra $a{n}, $v0, 16",
         "sra $a{n}, $v0, 24", "sra $a{n}, $s0, 0x10", "sra $a{n}, $s0, 0x18", "ANDI $a{n}, $s1, 0X00FF", "andi $a{n}, $s1, 0xf", "move $a{n}, $s1"]
TYPES = ["s32", "u32", "int", "signed int", "unsigned int", "s16", "u8", "float"]


def args(rng):
    callees = ["func_a", "bar", "draw"]
    decls = []
    locs = []
    for i in range(rng.randint(1, 3)):
        v = f"v{i}"
        locs.append(v)
        decls.append(f"    {rng.choice(TYPES[:6] if rng.random() < .85 else TYPES)} {v};")
    calls = []
    for _ in range(rng.randint(1, 3)):
        c = rng.choice(callees)
        a = [rng.choice(locs + ["(s32) " + locs[0], "base + i", "x", "3", "(u8) " + locs[0], "(s16)(a + b)", "foo(1)"]) for _ in range(rng.randint(1, 3))]
        calls.append(f"    {c}({', '.join(a)});")
    protos = []
    for c in callees:
        if rng.random() < .8:
            ps = ", ".join(rng.choice(["s32 a", "u32 b", "int", "int *p", "unsigned int q", "u8 c", "signed int z"]) for _ in range(rng.randint(1, 3)))
            protos.append(f"void {c}({ps});" if rng.random() < .9 else f"extern void {c}({ps});")
            if rng.random() < .1:
                protos.append(f"void {c}({ps});")
    asm = []
    for _ in range(rng.randint(1, 3)):
        pre = [rng.choice(["nop", "/* 12 */ addiu $sp, $sp, -8", "lui $a0, 1", "beqz $v0, .L1", "glabel x", ".L2:", "j .L3", "jr $ra"]) for _ in range(rng.randint(0, 2))]
        pre += [rng.choice(MASKS).format(n=rng.randint(0, 3)) for _ in range(rng.randint(0, 3))]
        asm += pre + [f"jal {rng.choice(callees)}"] + ([rng.choice(MASKS).format(n=rng.randint(0, 3))] if rng.random() < .3 else ["nop"])
    src = "\n".join(protos) + "\nvoid f(void) {\n" + "\n".join(decls) + "\n" + "\n".join(calls) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz", "\n".join(asm) if rng.random() < .95 else ""]


FUNCTIONS = {"call_argument_width.variants": args}
