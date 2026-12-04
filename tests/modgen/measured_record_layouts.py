"""Generators for measured_record_layouts.variants: the KMC record scan (asm listing with its branch graph and m2c C), the staged
layout constant (measured rows, with and without the forwarded call) and the next-record field after an advance, mutated."""
from . import common


def listing(lines, labels):
    """spimdisasm lines; `labels` maps an instruction index to the label line placed before it."""
    out = []
    for i, line in enumerate(lines):
        if i in labels:
            out.append(f"{labels[i]}:")
        out.append(f"/* {i * 4:04X} {0x80001000 + i * 4:08X} {0x10000000 + i:08X} */  {line}")
    return "\n".join(out) + "\n"


def scan(rng):
    s1, s2 = rng.randint(0, 4), rng.randint(0, 4)
    stride = ((1 << s1) + 1) << s2
    mask, table, records, count, value, flag, step = rng.choice([255, 0x7F, 15]), rng.choice([0x10, 0x14]), rng.choice([8, 0xC]), rng.choice([4, 6]), rng.choice([4, 8]), rng.choice([1, 4]), rng.choice([4, 8])
    z = rng.choice(["move $t0, $zero", "addu $t0, $zero, $zero"])
    zero = rng.choice(["0($a1)", "($a1)"])
    lines = [f"andi $a1, $a1, {mask}", f"sll $v0, $a1, {s1}", f"lw $v1, {table}($a0)", "addu $v0, $v0, $a1", f"sll $v0, $v0, {s2}", "addu $t1, $v1, $v0",
             f"lbu $v0, {count}($t1)", f"lw $a1, {records}($t1)", "beqz $v0, .LA", z, f"addiu $a0, $a1, {value}", f"lw $v0, {zero}", "bnel $v0, $a2, .LB",
             "addiu $t0, $t0, 1", f"lb $v0, -{flag}($a0)", "bnel $v0, $zero, .LB", "addiu $t0, $t0, 1", "j .LA", "sw $a3, 0($a0)", f"addiu $a0, $a0, {step}",
             f"lbu $v1, {count}($t1)", f"andi $v0, $t0, {mask}", "sltu $v0, $v0, $v1", "bnez $v0, .LC", f"addiu $a1, $a1, {step}", "jr $ra", "nop"]
    asm = listing(lines, {11: ".LC", 19: ".LB", 25: ".LA"})
    hexm = lambda v: rng.choice([str(v), hex(v)])  # noqa: E731
    src = (f"void f(void *obj, s32 idx, s32 key, s32 val) {{\n    s32 *rec;\n    s32 i;\n    void *entry;\n    void *cell;\n\n"
           f"    entry = M2C_FIELD(obj, s32 *, {hexm(table)}) + ((idx & {hexm(mask)}) * {stride});\n    rec = M2C_FIELD(entry, s32 **, {hexm(records)});\n    i = 0;\n"
           f"    if (M2C_FIELD(entry, u8 *, {hexm(count)}) != 0) {{\n        cell = rec + {hexm(value)};\nloop:\n        if (*rec != key) {{\n            i += 1;\n            goto adv;\n        }}\n"
           f"        if (M2C_FIELD(cell, s8 *, -{hexm(flag)}) != 0) {{\n            i += 1;\nadv:\n            cell += {hexm(step)};\n            rec += {hexm(step)};\n"
           f"            if ((u32) (i & {hexm(mask)}) >= (u8) M2C_FIELD(entry, u8 *, {hexm(count)})) {{\n            }} else {{\n                goto loop;\n            }}\n"
           f"        }} else {{\n            M2C_FIELD(cell, s32 *, 0) = val;\n        }}\n    }}\n}}\n")
    rows = [[" ", "nop", "nop"] for _ in range(rng.randint(25, 40))]
    return src, "f", "", rows, asm


def layout(rng):
    base, inn, out, add, lit = rng.choice([0x10, 0x14]), rng.choice([4, 8]), rng.choice([0xC, 0x10]), rng.choice([1, 8]), rng.choice([100, 0x40])
    rows = [[" ", "nop", "nop"] for _ in range(rng.randint(2, 6))]
    rows += [[" ", f"lw $v1, {base}($a0)", f"lw $v1, {base}($a0)"], ["i", f"lw $v0, {inn}($v1)", ""], [" ", "lui $at, %hi(sym)", "lui $at, %hi(sym)"],
             [" ", "sw $zero, %lo(sym)($at)", "sw $zero, %lo(sym)($at)"], ["i", "", f"lw $v0, {inn}($v1)"], [" ", f"addiu $v0, $v0, {add}", f"addiu $v0, $v0, {add}"],
             [" ", f"sw $v0, {out}($v1)", f"sw $v0, {out}($v1)"]]
    three = rng.random() < .4
    asm = ""
    callee = "cb"
    if three:
        rows += [[" ", f"lw $v0, 0x18($a0)", "lw $v0, 0x18($a0)"], [" ", f"jal {callee}", f"jal {callee}"], ["i", "lw $a1, 0x20($v0)", "lw $a0, 0x20($v0)"]]
        asm = f"/* 0 80001000 0C000000 */  jal {callee}\n/* 4 80001004 00000000 */  nop\n"
    rows += [[" ", f"addiu $a1, $zero, {lit}", f"addiu $a1, $zero, {lit}"]] + [[" ", "sw $a1, 0($a2)", "sw $a1, 0($a2)"] for _ in range(3)]
    rows += [[" ", "subu $v0, $a1, $v0", "subu $v0, $a1, $v0"], [" ", "subu $a1, $a1, $v0", "subu $a1, $a1, $v0"]]
    rows += [[" ", "nop", "nop"] for _ in range(rng.randint(8, 16))]
    proto = f"M2C_UNK {callee}(s32); /* extern */\n" if three else ""
    call = f"    {callee}(M2C_FIELD(M2C_FIELD(arg, void **, 0x18), s32 *, 0x20));\n" if three else ""
    src = (f"{proto}extern s32 sym;\nvoid f(void *arg) {{\n    s32 *p;\n\n    p = M2C_FIELD(arg, void **, {base});\n    M2C_FIELD(&sym, s32 *, 0) = 0;\n"
           f"    M2C_FIELD(p, s32 *, {out}) = (s32) (M2C_FIELD(p, s32 *, {inn}) + {add});\n    M2C_FIELD(p, s32 *, 0x20) = {lit};\n    M2C_FIELD(p, s32 *, 0x24) = {lit};\n"
           f"    M2C_FIELD(p, s32 *, 0x28) = (s32) ({lit} - M2C_FIELD(p, s32 *, 0x2C));\n    M2C_FIELD(p, s32 *, 0x30) = (s32) ({lit} - M2C_FIELD(p, s32 *, 0x34));\n{call}}}\n")
    return src, "f", "", rows, asm


def record_field(rng):
    stride = rng.choice([4, 8, 16, 0x20])
    sh = f"{stride:X}"
    count = stride // 2
    rows = [[" ", "nop", "nop"] for _ in range(rng.randint(0, 3))]
    rows += [["i", f"lhu $v0, {stride}($v1)", f"lhu $v0, {2 * stride}($v1)"], [" ", f"addiu $v1, $v1, {stride}", f"addiu $v1, $v1, {stride}"]]
    src = (f"typedef struct {{\n    unsigned short field_0;\n    unsigned short field_{sh};\n}} __repair_record_p;\nextern u16 *p;\n"
           f"void f(void) {{\n    p += {count};\n    if (((__repair_record_p *) p)->field_{sh} != 0) {{\n        g();\n    }}\n}}\n")
    return src, "f", "", rows, ""


EDITS = [("M2C_FIELD", "FIELD"), ("s32 *rec;", "s32 *rec;\n    s32 extra;"), ("lw", "ld"), ("goto loop", "goto adv"), ("u8 *, 4", "u8 *, 5"), (" = 0;", " = 1;"), ("sym", "sym2"),
         ("void *arg", "s32 arg"), ("field_0", "field_1"), ("extern u16 *p;", "extern s32 *p;"), ("p += ", "p += 1 + "), ("+= 4;", "+= 8;"), ("100", "101"), ("(s32) (", "(s32) ( ")]
ROW_EDITS = [("$v1", "$a1"), ("lw", "lh"), ("sym", "sy"), ("$zero", "$v0"), ("nop", "sw $a1, 4($a2)"), ("addiu", "addu"), ("subu $v0", "subu $v1")]


def args(rng):
    src, name, header, rows, asm = rng.choice([scan, layout, layout, record_field])(rng)
    src = common.mutate(rng, src, EDITS, (0, 0, 0, 0, 1))
    rows = [list(r) for r in rows]
    for _ in range(rng.choice([0, 0, 0, 1])):
        r = rng.choice(rows)
        k = rng.choice([1, 2])
        pairs = [(a, b) for a, b in ROW_EDITS if a in r[k]]
        if pairs:
            r[k] = common.mutate(rng, r[k], pairs, (1,))
    if asm and rng.random() < .25:
        asm = common.mutate(rng, asm, [("bnel", "bne"), (".LA", ".LZ"), ("addiu $a1, $a1, 4", "addiu $a1, $a1, 8"), ("jr $ra", "jr $v0"), ("nop", "nop\nnop")], (1,))
    if rng.random() < .04:
        header = "#define loop 1"
    return [src, name if rng.random() > .03 else "g", header, rows, asm]


FUNCTIONS = {"measured_record_layouts.variants": args}
