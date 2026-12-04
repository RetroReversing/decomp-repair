"""Generators for measured_indexed_storage.variants: the module's three shapes (guarded counter address, first indexed byte base,
relocated indexed word stores) with their measured rows and assembly, mutated so each template fires and fails in turn."""
import random

from . import common

FIELD = "M2C_FIELD(&{}, s32 *, {})"


def guarded(rng):
    a, b = rng.choice(["a", "cnt"]), rng.choice(["b", "pos"])
    ca, pb = FIELD.format(a, 4), FIELD.format(b, rng.choice([8, 8, 0xC]))
    pad = rng.choice(["    ", "  ", ""])
    src = (f"extern s32 {a};\nextern s32 {b};\nvoid f(void) {{\n{pad}if ({ca} < {pb}) {{\n{pad}    if ({ca} < 0) {{\n{pad}        {ca} = 0;\n{pad}    }}\n"
           f"{pad}    {pb} = {ca};\n{pad}}}\n}}\n")
    t = [f"op{i}" for i in range(32)]
    t[6], t[7], t[8], t[9], t[10], t[13], t[21] = "slt $v0, $a0, $a1", "beqz $v0, .L1", "nop", "bltzl $a0, .L2", "sw $zero, ($v1)", "lw $v1, ($v1)", "sw $v1, ($a2)"
    rows = [[" ", x, x] for x in t]
    for i, j in enumerate((2, 3, 0, 1, 5, 4)):
        rows[i] = ["r", t[i], t[j]]
    off_b = pb.rsplit(" ", 1)[1].rstrip(")")
    asm = (f"lui $v1, %hi({a} + 0x4)\naddiu $v1, $v1, %lo({a} + 0x4)\nlui $a2, %hi({b} + {off_b})\naddiu $a2, $a2, %lo({b} + {off_b})\n")
    return src, "f", "", rows, asm


def first_byte(rng):
    s1, s2 = rng.randint(0, 4), rng.randint(0, 4)
    scale = ((1 << s1) + 1) << s2
    first = rng.choice([3, 5, 0x10])
    T = ["lui $v1, %hi(base)", "lw $v1, %lo(base)($v1)", f"sll $a1, $a0, {s1}", "addu $a1, $a1, $a0", f"sll $a1, $a1, {s2}", "addiu $v0, $zero, -1",
         "addu $v1, $v1, $a1", f"sb $v0, {first}($v1)", "lui $v0, %hi(base)", "lw $v0, %lo(base)($v0)"]
    rows = [["i", "", T[2]], [" ", T[0], T[0]], [" ", T[1], T[1]], ["i", T[2], ""]] + [[" ", x, x] for x in T[3:]]
    rows += [[" ", "nop", "nop"] for _ in range(rng.randint(3, 9))]
    src = (f"extern s32 base;\nvoid f(s32 arg0) {{\n    s32 idx;\n    idx = arg0 * {scale};\n    M2C_FIELD((base + idx), s8 *, {first}) = -1;\n"
           f"    M2C_FIELD((base + idx), s8 *, 4) = -1;\n}}\n")
    return src, "f", "", rows, ""


def relocated(rng):
    n = rng.randint(3, 5)
    shift = rng.randint(1, 5)
    syms = [f"sym{i}" for i in range(n)]
    values = [rng.choice([5, 7, 0x12345678, 0x10000]) for _ in range(n)]
    rows = [[" ", "nop", "nop"], [" ", "nop", "nop"], ["s", f"sll $v1, $a0, {shift}", f"sll $a0, $a0, {shift + 2}"]]
    for s, v in zip(syms, values):
        load = [f"addiu $v0, $zero, {v}"] if v < 0x8000 else [f"lui $v0, 0x{v >> 16:x}", f"ori $v0, $v0, 0x{v & 0xFFFF:x}"]
        for x in load:
            rows.append([" ", x, x])
        rows.append([" ", f"lui $at, %hi({s})", f"lui $at, %hi({s})"])
        rows.append(["i", "addu $at, $at, $v1", "addu $at, $at, $a0"])
        rows.append([" ", f"sw $v0, %lo({s})($at)", f"sw $v0, %lo({s})($at)"])
    rows += [[" ", "jal callee", "jal callee"], ["i", "move $a1, $zero", "move $a0, $zero"]]
    rows += [[" ", "nop", "nop"] for _ in range(rng.randint(5, 9))]
    protos = "M2C_UNK callee(M2C_UNK); /* extern */\n" + "".join(f"extern M2C_UNK {s};\n" for s in syms)
    body = "".join(f"    *(&{s} + idx) = {v};\n" for s, v in zip(syms, values))
    src = f"{protos}void f(s32 arg0) {{\n    s32 idx;\n    idx = arg0 << {shift};\n{body}    callee(0);\n}}\n"
    return src, "f", "", rows, rng.choice(["glabel f\njal callee\nnop\n", "move $a2, $a0\njal callee\nnop\n", "addiu $a0, $zero, 1\njal callee\nnop\n"])


EDITS = [("s32 *, 4", "s32 *, 5"), ("M2C_UNK sym0", "s32 sym0"), ("sym1", "sym0"), ("callee(0)", "callee(1)"), ("<< ", "* "), ("extern s32 base;", "extern volatile s32 base;"),
         ("idx", "i"), ("(s32 arg0)", "(u8 arg0)"), (" = 5;", " = 6;"), ("< 0", "< 1"), ("= 0;", "= 1;"), ("M2C_FIELD(&b", "M2C_FIELD(&c")]
ROW_EDITS = [("$a0", "$a1"), ("$v1", "$v0"), ("%hi", "%lo"), ("nop", "move $v0, $v0"), ("sw", "sh"), ("addu $at", "addu $a1"), ("move $a1", "move $a2"),
             ("sll", "srl"), ("-1", "-2"), ("jal callee", "jal other"), ("beqz", "bnez")]


def args(rng):
    src, name, header, rows, asm = rng.choice([guarded, first_byte, relocated])(rng)
    src = common.mutate(rng, src, EDITS, (0, 0, 0, 0, 1, 2))
    rows = [list(r) for r in rows]
    for _ in range(rng.choice([0, 0, 0, 0, 1, 2])):
        r = rng.choice(rows)
        k = rng.choice([1, 2])
        pairs = [(a, b) for a, b in ROW_EDITS if a in r[k]]
        if pairs:
            r[k] = common.mutate(rng, r[k], pairs, (1,))
    if rng.random() < .04:
        rows = rows[:rng.randrange(len(rows))]
    if rng.random() < .1:
        header = rng.choice(["volatile s32 a;", "extern volatile s32 base;", "#define cnt 1"])
    return [src, name if rng.random() > .03 else "g", header, rows, asm]


FUNCTIONS = {"measured_indexed_storage.variants": args}
