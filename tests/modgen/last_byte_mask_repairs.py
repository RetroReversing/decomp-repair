"""Generators for last_byte_mask_repairs: measured rows with one `andi ..., 0xff` vs `0x7f` difference, and the `*(u8 *)((u8 *)&sym + (i * 4)) & 0x7F == K` guard."""


def window(rng, k=None):
    k = rng.choice([1, 3, 9, 0x10, 0x20, 127, 128, 200]) if k is None else k
    dest, src, imm = rng.sample(["$v0", "$v1", "$a0", "$a1", "$t0"], 3)
    lit = rng.choice([str(k), hex(k)]) if rng.random() < .9 else f"0x{k:X}"
    load = f"lbu {src}, 0x10({rng.choice(['$a0', '$v0'])})"
    imm_row = f"addiu {imm}, $zero, {lit}"
    pair = [load, imm_row]
    if rng.random() < .3:
        pair.reverse()
    mask_a = f"andi {dest}, {src}, 0xff"
    mask_b = f"andi {dest}, {src}, " + rng.choice(["0x7f"] * 9 + ["0xff", "0x3f", "0x07f"])
    if rng.random() < .05:
        mask_b = mask_b.replace(src, rng.choice(["$t9", "$s0"]))
    branch_regs = [dest, imm] if rng.random() < .8 else [imm, dest]
    if rng.random() < .1:
        branch_regs = [dest, dest]
    br = f"{rng.choice(['beq', 'bne', 'beql'])} {branch_regs[0]}, {branch_regs[1]}, 0x40"
    rows = [[" ", "nop", "nop"], [" ", pair[0], pair[0]], [" ", pair[1], pair[1]], ["i", mask_a, mask_b], [" ", br, br], [" ", "nop", "nop"]]
    if rng.random() < .1:
        rows[rng.randrange(len(rows))][0] = "r"
    if rng.random() < .05:
        rows[0][2] = "addiu $sp, $sp, 8"
    if rng.random() < .1:
        rows = rows[rng.randint(1, 4):]
    return rows, k, lit


def source(rng, k, lit):
    sym = rng.choice(["D_80123", "gTab"])
    idx = rng.choice(["i", "idx", "n"])
    ty = rng.choice(["u8", "unsigned char", "unsigned  char"])
    mul = rng.choice(["4", "0x10", "12"])
    cmp_k = k if rng.random() < .85 else k + 1
    op = rng.choice(["==", "!="])
    load = f"*({ty} *)(({ty} *)&{sym} + ({idx} * {mul}))"
    mask = rng.choice(["0x7F", "0x7f", "0X7FU", "0x7fu", "0xFF"])
    ind = rng.choice(["    ", "\t", "  ", " x "])
    cmt = rng.choice([""] * 10 + [" /* c */", " // c"])
    guard = f"if (({load} & {mask}) {op} {cmp_k}){cmt} {{"
    sig = rng.choice([f"s32 {idx}", f"u32 {idx}", f"int {idx}, int z", f"char {idx}"])
    pre = rng.choice([""] * 6 + [f"s32 repair_byte_flag;", "int repair_byte_offset;"])
    extra = ""
    if rng.random() < .15:
        extra = f"\n    {rng.choice(['', '    '])}if (({load} & 0x7F) == {k}) {{\n        y();\n    }}"
    return f"extern u8 {sym};\ns32 f({sig}) {{\n    {pre}\n{ind}{guard}\n        x();\n    }}{extra}\n    return 0;\n}}\n"


def variants(rng):
    rows, k, lit = window(rng)
    return [source(rng, k, lit), rng.choice(["f"] * 19 + ["g"]), rows, rng.choice([""] * 8 + ["int repair_byte_offset;"])]


def residual(rng):
    return [window(rng)[0]]


def legacy(rng):
    rows, k, lit = window(rng)
    lines = []
    for r in rows:
        lines.append(rng.choice(["/* 1000 80000000 0C000000 */ ", "  /* 2 3 */\t", "/* x */ ", "# "]) + (r[1] if r[0] != "i" else r[1]))
        if rng.random() < .1:
            lines.append("    .L00:")
    # the legacy reader takes the unchanged (mask 0xff) side of each row
    return [source(rng, k, lit), "f", rng.choice(["\n", "\r\n", "\n\n"]).join(lines)]


FUNCTIONS = {"last_byte_mask_repairs.variants": variants, "last_byte_mask_repairs.residual": residual, "last_byte_mask_repairs.legacy_candidate": legacy}
