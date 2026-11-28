"""Generators for target_stack_event_record (tests/module_diff.py): the repository test's draft (four stack-offset locals posted by address twice) and target assembly with repeated `addiu $a1, $sp, N`, field stores and a `jal`, each piece randomly damaged."""

STORES = ["sh $v0, 0x{b:x}($sp)", "sw $s1, 0x{c:x}($sp)", "sw $v1, 0x{d:x}($sp)", "sb $s5, 0x{e:x}($sp)"]


def asm_text(rng, base):
    lines = []
    for rep in range(rng.choice([2, 2, 2, 3])):
        parts = [f"addiu $a1, $sp, {rng.choice([hex(base), str(base), hex(base)])}"]
        stores = [s.format(b=base, c=base + 4, d=base + 8, e=base + 12) for s in STORES]
        stores = [s for s in stores if rng.random() < .985]
        if rep == 1 and rng.random() < .5:
            stores = stores[:3]
        parts += stores
        call = rng.choice(["jal post"] * 9 + ["jal other"])
        k = len(parts) if rng.random() < .85 else rng.randint(0, len(parts))
        parts.insert(max(1, k), call)
        parts.append("nop")
        if rng.random() < .3:
            parts.insert(1, "/* 12 3 */ lw $t0, 4($sp)")
        lines += parts
        lines += rng.choice([[], [], ["glabel foo"], ["done:"]])
    out = "\n".join(lines)
    return out + rng.choice(["", "\n"])


def source(rng, base):
    n = [f"sp{v:X}" for v in (base, base + 4, base + 8, base + 12)]
    decl = [f"    s32 {n[0]};", f"    void *{n[1]};", f"    s32 {n[2]};", f"    u8 {n[3]};"]
    if rng.random() < .05:
        decl[rng.randrange(4)] = ""
    def post(k):
        head = [f"        {n[0]} = {rng.choice(['0x16', 'value', '3'])};", f"        {n[1]} = voice;", f"        {n[2]} = value;"]
        if k:
            head.insert(rng.randint(1, 3), f"        {n[3]} = 2;")
        if rng.random() < .1:
            head.pop()
        return "\n".join(head) + f"\n        post(queue, &{n[0]}, value);"
    extra = rng.choice(["", "", "", "", "", "", "", "    " + n[0] + " = value + 1;\n    use(" + n[0] + ");\n", f"    use({n[1]});\n", f"    x = obj->{n[1]};\n", f"    {{ int {n[1]}; use({n[1]}); }}\n"])
    return (f"void f(void *queue, void *voice, int value) {{\n" + "\n".join(decl) + "\n    if (value) {\n" + post(0)
            + "\n    } else {\n" + post(1) + "\n    }\n" + extra + "}\n")


def args(rng):
    base = rng.choice([0x20] * 8 + [0x1C, 0x40, 0x10, 0x84, 0x22])
    src = source(rng, base)
    asm = asm_text(rng, base) if rng.random() < .97 else None
    header = rng.choice([""] * 12 + ["typedef volatile int s32;", "#define u8 unsigned char"])
    return [src, "f" if rng.random() < .95 else "g", asm, header]


def bases_args(rng):
    return [asm_text(rng, rng.choice([0x20, 0x1C, 0x40, 0x10, 0x84, 0x22]))]


FUNCTIONS = {"target_stack_event_record.variants": args, "target_stack_event_record.target_bases": bases_args}
