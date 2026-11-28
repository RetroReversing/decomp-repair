"""Generators for measured_conditional_call_stage.variants: the conditional global read plus the later call in m2c C,
the measured rows, and the symbol table the Python's `resolve` callback answers from (WRAPPERS turns it into the closure)."""

def wrapper(source, name, header, rows, symbols):
    from decomprepair import measured_conditional_call_stage as mod
    return mod.variants(source, name, header, rows, resolve=lambda n: symbols.get(n))


def rows(rng, slot, cond, field, test, value, callee, good):
    target = [f"lui $v0, %hi({slot})", f"lw $v0, %lo({slot})($v0)", f"lui $v1, %hi({cond})", f"lw $v1, %lo({cond})($v1)",
              f"sh $zero, {field}($v0)", f"lh $v1, {test}($v1)", "bnez $v1, .L1", "nop", "move $a0, $s0", f"addiu $a1, $zero, {value}",
              f"jal {callee}", "nop"]
    cand = [f"lui $v0, %hi({slot})", f"lw $v0, %lo({slot})($v0)", f"sh $zero, {field}($v0)", f"lui $v0, %hi({cond})",
            f"lw $v0, %lo({cond})($v0)", f"lh $v1, {test}($v0)", "bnez $v1, .L1", "nop", f"addiu $a1, $zero, {value}", f"jal {callee}",
            "move $a0, $s0"]
    if not good:
        r = rng.random()
        if r < .25:
            cand[2] = "sh $zero, 0x99($v0)"
        elif r < .4:
            target[10] = "jal other"
        elif r < .55:
            cand[8] = "addiu $a1, $zero, 9"
        elif r < .7:
            target[2] = f"lui $v1, %hi(nope)"
        elif r < .85:
            target[5] = "lh $v1, 0x66($v1)"
        else:
            cand.pop(1)
    out = []
    for k in range(max(len(target), len(cand))):
        out.append([rng.choice(["i", ""]), (target[k] if k < len(target) else "").replace(", ", ",  ") if rng.random() < .2 else (target[k] if k < len(target) else ""),
                    cand[k] if k < len(cand) else ""])
    return out


def variants(rng):
    base = rng.choice(["D_80100000", "gState", "g_base"])
    ms, mc = rng.choice(["0x0", "0x4", "8"]), rng.choice(["0xC", "0x10", "20"])
    if ms == mc:
        mc = "0x30"
    field, test, value = rng.choice(["0x2", "0x1A", "26"]), rng.choice(["0x1C", "0x8", "4"]), rng.choice(["3", "0x10", "7"])
    callee = rng.choice(["func_80002000", "set_state"])
    owner, choice, ones = rng.choice([("arg0", "temp_a1", "x"), ("obj", "var_a1", "y")])
    elsebody = rng.choice(["\n        func_80003000(1);\n        ", "\n        ", " temp = 1; ", "\n        g(2);\n        "])
    ptr = rng.choice([f"{ms}", ms])
    src = (f"void f(s32 {owner}) {{\n    s32 {choice};\n\n    M2C_FIELD(sp, s8 *, 0x10) = 1;\n"
           f"    M2C_FIELD(M2C_FIELD(&{base}, void **, {ms}), u16 *, {field}) = 0U;\n"
           f"    if (M2C_FIELD(M2C_FIELD(&{base}, void **, {mc}), s16 *, {test}) == 0) {{\n        {choice} = 5;\n    }} else {{{elsebody}{choice} = {value};\n    }}\n"
           f"    {callee}({owner}, {choice});\n}}\n")
    r = rng.random()
    if r < .04:
        src = src.replace("s16 *", "s32 *")
    elif r < .08:
        src = src.replace("0U", "0")
    elif r < .12:
        src = src.replace("5;", "5; // c", 1)
    elif r < .15:
        src = src.replace("f(s32 " + owner, "f(void *" + owner)
    elif r < .18:
        src = src.replace("goto", "") + "    goto end;\n"
    if rng.random() < .03:
        src = src.replace(f"0x10) = 1", "010) = 1")
    slot_sym, cond_sym = "D_slot1", "D_cond1"
    addr = rng.choice([0x80100000, 0x80200000])
    symbols = {base: addr, slot_sym: addr + int(ms, 0), cond_sym: addr + int(mc, 0)}
    if rng.random() < .1:
        symbols[cond_sym] += 4
    if rng.random() < .05:
        del symbols[base]
    return [src, "f", rng.choice(["", "", "#define sp 1", f"#define {owner} 2"]), rows(rng, slot_sym, cond_sym, field, test, value, callee, rng.random() < .85), symbols]


FUNCTIONS = {"measured_conditional_call_stage.variants": variants}
WRAPPERS = {"measured_conditional_call_stage.variants": wrapper}
