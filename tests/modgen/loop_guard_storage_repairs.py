"""Generators for loop_guard_storage_repairs: a signed byte counter guarding two `if (i < bound)` blocks, the optional stale copy
`alias = i;` (with the asm evidence of a masked, shifted counter) and `(dest = f() == i)` result tests."""
NAME = "func_80001234"


def _asm(rng):
    if rng.random() < .15:
        return ""
    lines = []
    ctr = rng.choice(["$s0", "$s1", "$v1"])
    lines.append(f"addiu {ctr}, {ctr}, {rng.choice(['1', '0x1', '2'])}" if rng.random() < .93 else "nop")
    mask = rng.choice(["$v0", "$a1", "$t0"])
    lines.append(f"andi {mask}, {ctr}, {rng.choice(['0xff', '0xFF', '0xf'])}")
    if rng.random() < .93:
        lines.append(f"sll $v1, {ctr}, {rng.choice(['24', '0x18', '8'])}")
    lines.append(f"{rng.choice(['addu', 'or', 'move'])} $a0, {mask if rng.random() < .93 else '$t9'}, $zero")
    lines += ["nop"] * rng.randint(0, 3)
    lines.append("jal func_80002000")
    rng.shuffle(lines) if rng.random() < .05 else None
    return "\n".join(lines) + "\n"


def variants(rng):
    ty = rng.choice(["s8"] * 8 + ["signed char", "s16", "u8"])
    idx, bound, dest, alias = "i", rng.choice(["limit", "limit", "lim2"]), rng.choice(["r", "res"]), rng.choice(["c", "cnt"])
    decls = [f"    {ty} {idx};"]
    if rng.random() < .9:
        decls.append(f"    s32 {dest};")
    if rng.random() < .75:
        decls.append(f"    s32 {alias};")
    if rng.random() < .03:
        decls.append(f"    s32 {bound};")
    blocks = []
    for k in range(rng.choice([2] * 12 + [3, 1])):
        inner = []
        if k == 0 and rng.random() < .7:
            inner.append(f"        {alias}2 = {alias};" if rng.random() < .2 else f"        g({alias});")
        if rng.random() < .9:
            test = rng.choice([f"({dest} = h() == {idx})", f"({dest} = k == {idx})", f"({dest} = k == {idx})", f"({dest} = k == {idx})", f"(x = k == {idx})"])
            inner.append(f"        if {test} {{\n            {rng.choice([dest, dest, 'z'])} = {rng.choice(['0', '1', 'f()'])};\n        }}")
        if rng.random() < .3:
            inner.append(f"        {dest} = 2;")
        blocks.append(f"    if ({idx} < {bound}) {{\n" + "\n".join(inner) + "\n    }")
    pre = []
    if rng.random() < .8:
        pre.append(f"    {idx} = 0;")
    if rng.random() < .8:
        pre.append(f"    {alias} = {idx};")
        if rng.random() < .3:
            pre.append(f"    {alias} = {idx};")
    ext = rng.choice([f"extern u8 {bound};"] * 8 + [f"extern unsigned char {bound};", f"extern s32 {bound};", ""])
    head = ext + "\n"
    if rng.random() < .05:
        head += "#if 1\n#endif\n"
    if rng.random() < .05:
        head += "typedef volatile u8 vu8;\n"
    src = head + f"void {NAME}(void) {{\n" + "\n".join(decls) + "\n" + "\n".join(pre + blocks) + "\n}\n"
    header = rng.choice([""] * 12 + [f"#define {alias} 3\n", f"#define {dest} q\n", f"#define {bound} 5\n"])
    return [src, NAME if rng.random() < .97 else "other", _asm(rng), header]


FUNCTIONS = {"loop_guard_storage_repairs.variants": variants}
