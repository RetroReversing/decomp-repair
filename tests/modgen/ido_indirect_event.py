"""Generators for ido_indirect_event (tests/module_diff.py): the measured IDO callback listing and the m2c draft with its address-taken event word."""
NAME = "func_80001234"


def listing(rng, ev):
    ins = ["addiu $sp, $sp, -56", f"addiu $t6, $zero, {ev}", "sw $ra, 20($sp)", "sw $t6, 44($sp)", "lw $t7, 68($a0)", "sll $t8, $a1, 2",
           "subu $t8, $t8, $a1", "sll $t8, $t8, 5", "addu $t9, $t7, $t8", rng.choice(["lw $v1, ($t9)", "lw $v1, 0($t9)"]), "addiu $a1, $sp, 44",
           "lw $v0, 40($v1)", "lw $t9, 44($v0)", "lh $t0, 40($v0)", "jalr $t9", "addu $a0, $t0, $v1", "lw $ra, 20($sp)", "addiu $sp, $sp, 56",
           "jr $ra", "nop"]
    r = rng.random()
    if r < .08:
        ins[rng.randrange(len(ins))] = "nop"
    elif r < .12:
        ins.pop(rng.randrange(len(ins)))
    elif r < .16:
        ins[0] = "addiu $sp, $sp, -64"
    if rng.random() < .25:  # numeric registers and 0x spellings
        ins = [x.replace("$sp", "$29").replace("$ra", "$31").replace("$a0", "$4").replace("$t9", "$25") for x in ins]
    if rng.random() < .1:
        ins = [x.replace("-56", "-0x38") for x in ins]
    out = []
    for k, x in enumerate(ins):
        out.append(f"/* {0x1000 + 4 * k:X} {0x80001000 + 4 * k:08X} {0x27BDFFC8 + k:08X} */  {x}" + rng.choice(["", "  # c", "\t"]))
        if rng.random() < .05:
            out.append(".size x, . - x")
    return "\n".join(out) + rng.choice(["", "\n"])


def make(rng):
    ev = rng.choice([1, 2, 17, 0x20, 0x7fff, 40000])
    ev_s = rng.choice([str(ev), str(ev), hex(ev)])
    asm_ev = ev if rng.random() < .9 else ev + 1
    owner, index, obj, meth, slot = rng.choice([("arg0", "arg1", "var_v1", "var_v0", "sp2C"), ("a", "b", "c", "d", "e")])
    if rng.random() < .05:
        obj = owner
    sp = lambda: rng.choice([" ", " ", "\n    ", "  "])
    body = (f"s32 {slot};{sp()}void *{meth};{sp()}void *{obj};{sp()}{slot} = {ev_s};{sp()}{obj} = *(M2C_FIELD({owner}, s32 *, 0x44) + ({index} * 0x60));{sp()}"
            f"{meth} = M2C_FIELD({obj}, void **, 0x28);{sp()}M2C_FIELD({meth}, M2C_UNK (**)(void *, s32 *), 0x2C)(M2C_FIELD({meth}, s16 *, 0x28) + {obj}, &{slot});")
    if rng.random() < .06:
        body = body.replace("0x44", "0x48")
    sig = rng.choice([f"void {NAME}(void *{owner}, s32 {index})"] * 8 + [f"void {NAME}(void *{owner}, u32 {index})"])
    src = f"{sig} {{\n    {body}\n}}\n"
    if rng.random() < .1:
        src = "M2C_FIELD\n" + src if rng.random() < .0 else src
    if rng.random() < .05:
        src = src.replace("M2C_FIELD", "FIELD")
    header = rng.choice([""] * 8 + [f"void {NAME}(void *, s32);", "int __m2c_event_x;"])
    return src, asm_ev, header


def rewrite(rng):
    src, ev, header = make(rng)
    return [src, NAME, listing(rng, ev), header]


def applies(rng):
    return [listing(rng, rng.choice([5, 9, 0x20]))]


FUNCTIONS = {"ido_indirect_event.rewrite": rewrite, "ido_indirect_event.applies": applies}
