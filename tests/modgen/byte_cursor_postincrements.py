"""Generators for byte_cursor_postincrements: the four-byte cursor reader and the variable-width word reader."""
from . import common

REGS = ["$t1", "$v0", "$a2", "$a3", "$t0", "$t2", "$a0", "$zero", "$s0", "$v1"]


def four_asm(rng):
    cur = rng.choice(["$t1"] * 40 + REGS)
    field = rng.choice(["12", "12", "16", "0", "", "0x10", "32768", "6"])
    nxt = rng.choice(["$v0", "$t0", "$t0", "$a1"])
    byt = [rng.choice(["$v0", "$v0", "$a2"]), rng.choice(["$a2", "$a2", "$v0"]), rng.choice(["$a3", "$a3", "$t2"]),
           rng.choice(["$t0", "$t0", "$a3"])]
    byt[0] = "$v0" if rng.random() < .9 else byt[0]
    rows = [f"lw {cur}, {field}($a0)"]
    for i in range(4):
        adv = i + 1 if rng.random() > .012 else i + 2
        f2 = field if rng.random() > .012 else "20"
        idx = i if rng.random() > .012 else i + 1
        rows += [f"addiu {nxt}, {cur}, {adv}", f"sw {nxt}, {f2}($a0)", f"lbu {byt[i]}, {idx}({cur})"]
    sh = lambda a, b: rng.choice([str(a), hex(a)]) if rng.random() > .012 else str(b)
    f, s, t, l = byt
    rows += [f"sll {f}, {f}, {sh(24, 16)}", f"sll {s}, {s}, {sh(16, 8)}", f"or {f}, {f}, {s}", f"sll {t}, {t}, {sh(8, 4)}",
             f"or {f}, {f}, {t}", "jr $ra", f"or {f}, {f}, {l}"]
    if rng.random() < .1:
        rows.insert(rng.randint(0, len(rows)), rng.choice(["nop", "glabel f", "# c", "/* 0 */"]))
    if rng.random() < .05:
        rows.pop(rng.randrange(len(rows)))
    if rng.random() < .3:
        rows = ["glabel f"] + rows + ["endlabel f"]
    return "\n".join(rows) + "\n"


def four_src(rng, name):
    base = rng.choice(["owner", "p"])
    cur = rng.choice(["snapshot", "c"])
    field = rng.choice(["12", "12", "12", "16", "0x10"])
    adv = [i + 1 if rng.random() > .012 else i + 2 for i in range(4)]
    wr = "\n".join(f"    M2C_FIELD({base}, void **, {field if rng.random() > .01 else 8}) = (void *) ({cur} + {adv[i]});" for i in range(4))
    shifts = [24, 16, 8]
    rd = " | ".join(f"(M2C_FIELD({cur}, u8 *, {i}) << {shifts[i] if rng.random() > .01 else 3})" for i in range(3))
    ret = "s32" if rng.random() > .012 else "u32"
    src = (f"{ret} {name}(void *{base if rng.random() > .012 else 'q'}) {{\n    void *{cur};\n    {cur} = M2C_FIELD({base}, void **, {field});\n"
           f"{wr}\n    return {rd} | M2C_FIELD({cur}, u8 *, 3);\n}}\n")
    if rng.random() < .1:
        src = src.replace("\n    return", "\n    do_x();\n    return")
    if rng.random() < .4:
        src = "#define M2C_FIELD(e, t, o) 0\n" + src if rng.random() < .1 else src
    return src


def var_pair(rng):
    out, cur = rng.choice([("out", "cursor"), ("o", "c")])
    slot = rng.choice(["20", "20", "0x14", "8"])
    nm = rng.choice(["f", "f", "g"])
    width = rng.choice(["s16", "s16", "s32"])
    ret = "void *"
    src = (f"{ret}{nm}(void *{out}, void *{cur}) {{\n    {width} high;\n    u8 first;\n    void *next;\n"
           f"    first = M2C_FIELD({cur}, u8 *, 0);\n    next = (void *)({cur}); next = (void *)((char *)next + (s32)(1));\n"
           f"    if ((u32) (first & 0xFF) < 0x80U) {{\n        M2C_FIELD({out}, s16 *, {slot}) = (s16) first;\n    }} else {{\n"
           f"        high = (first & 0x7F) << 8;\n        M2C_FIELD({out}, s16 *, {slot}) = high;\n        next += 1;\n"
           f"        M2C_FIELD({out}, s16 *, {slot}) = (s16) (high + M2C_FIELD({cur}, u8 *, 1));\n    }}\n    return next;\n}}\n")
    if rng.random() < .15:
        src = src.replace("0x80U", "0x80")
    asm_slot = rng.choice(["20", "20", "20", "24"])
    ops = ["lbu $v1, 0($a1)", "andi $v0, $v1, 255", "sltiu $v0, $v0, 128", "beqz $v0, .Ltwo", "addiu $a1, $a1, 1", "j .Ldone",
           f"sh $v1, {asm_slot}($a0)", "andi $v0, $v1, 127", "sll $v0, $v0, 8", f"sh $v0, {asm_slot}($a0)", "lbu $v1, 0($a1)",
           "addiu $a1, $a1, 1", "addu $v0, $v0, $v1", f"sh $v0, {asm_slot}($a0)", "jr $ra",
           rng.choice(["move $v0, $a1", "addu $v0, $a1, $zero", "move $v0, $a2"])]
    if rng.random() < .1:
        ops[3] = "beqz $v0, .Ldone"
    if rng.random() < .1:
        ops[10] = "lbu $v1, 4($a1)"
    labels = {7: ".Ltwo:\n", 14: ".Ldone:\n"}
    asm = "\n".join(f"{labels.get(i, '')}/* {i*4:06X} {0x80000000+i*4:08X} 00000000 */ {line}" for i, line in enumerate(ops))
    return src, nm, asm


def args_rewrite(rng):
    if rng.random() < .55:
        return [four_src(rng, "next_word"), "next_word", four_asm(rng), rng.choice(["", "", "", "#define __repair_cursor_byte0 s"])]
    src, nm, asm = var_pair(rng)
    return [src, rng.choice([nm, nm, "f"]), asm, rng.choice(["", "", "", "void *f(void *, void *);"])]


def args_applies(rng):
    return [four_asm(rng)]


FUNCTIONS = {"byte_cursor_postincrements.rewrite": args_rewrite, "byte_cursor_postincrements.applies": args_applies}
