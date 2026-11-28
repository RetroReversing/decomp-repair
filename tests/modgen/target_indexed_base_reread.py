"""Generators for target_indexed_base_reread (tests/module_diff.py): a listing with the reloaded table pointer after a call, and the draft
that kept the indexed channel-table address across callbacks."""
NAME = "func_80001234"


def variants(rng):
    off, byte, flt = rng.choice([(0x10, 0x4, 0x8), (8, 12, 16), (0x20, 0x1c, 0x24)])
    t = lambda v: rng.choice([str(v), hex(v)]) if rng.random() < .3 else str(v)
    asm = ["addiu $sp, $sp, -0x20", "lw $t9, 0x10($gp)", rng.choice(["jalr $t9", "jal foo", "jr $ra"]), "nop", rng.choice(
        [f"lw $t1, {t(off)}($s0)", f"LW $t1, {t(off)}($s0)", f"lw $t1,{t(off)}($s0)"]), "sll $t2, $s1, 4", "addu $t3, $t2, $t1",
        f"lbu $t4, {t(byte)}($t3)", f"lwc1 $f0, {t(flt)}($t3)"]
    if rng.random() < .15:
        asm[5] = "sll $t2, $s1, 3"
    if rng.random() < .15:
        asm[6] = "addu $t3, $t2, $t5"
    if rng.random() < .1:
        asm.insert(4, "/* c */ nop")
    if rng.random() < .05:
        asm[4] = "lw $t1, 010($s0)"
    if rng.random() < .1:
        asm[2] = "nop"
    pb, pf, po = byte, flt, off
    if rng.random() < .15:
        pb += 4
    if rng.random() < .1:
        po += 4
    old, root, new, idx = rng.choice([("p", "base", "q", "i"), ("tbl", "obj", "cur", "ch")])
    fo = lambda v: rng.choice([str(v), hex(v)])
    mid = rng.choice(["cb(a);"] * 6 + ["M2C_FIELD(x, void (*)(void), 4)(a);"] * 3 + ["cb(a);", "M2C_FIELD(x, void (*)(void), 4)(a);", "x = 1;", f"{root} = 3;", f"{idx}++;", f"{idx} += 2;", ""])
    mult = rng.choice(["0x10", "16"] * 4 + ["8"])
    src = (f"void {NAME}(u8 *{root}, s32 {idx}) {{\n    u8 *{old};\n    u8 *{new};\n"
           f"    {old} = (u8 *) {root} + {fo(po)};\n    {old} = *(u8 **) {old} + {idx} * {mult};\n"
           f"    {mid}\n"
           f"    {new} = {old};\n    b = (u8) (((u8 *) {old})[{fo(pb)}]);\n    y = z + M2C_FIELD({new}, f32 *, {fo(pf)});\n}}\n")
    return [src, NAME, "\n".join(asm)]


FUNCTIONS = {"target_indexed_base_reread.variants": variants}
