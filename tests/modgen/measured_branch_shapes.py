"""Generators for measured_branch_shapes: the four measured shapes (lookup loop exit, constant store, mask divisor, mode defaults),
as an m2c draft plus the compared listing rows, mutated so each check both holds and fails."""
from . import common

HEADERS = [""] * 14 + ["#define total 1", "#define mode_x 1", "int repair_lookup_exit;", "#define a1 x"]


def lookup(rng):
    reg = rng.choice(["$v0", "$v0", "$a1"])
    tn = rng.choice(["0x20", "32"])
    an = rng.choice(["0x48", "72"])
    rows = [(" ", "nop", "nop")] * rng.randint(0, 2)
    rows += [(" ", f"lhu {reg}, 4($a0)", f"lhu {reg}, 4($a0)"), (" ", f"beqz {reg}, 0x40", f"beqz {reg}, 0x40")]
    rows += [(" ", "nop", "nop")] * rng.randint(0, 3)
    rows += [("r", f"beqz {reg}, 0x40", f"beqz {reg}, {an}")]
    rows += [(" ", "nop", "nop")] * rng.randint(0, 3)
    rows += [(" ", f"beq $v1, $a2, {an}", f"beq $v1, $a2, {an}")]
    index = [i for i, r in enumerate(rows) if r[0] == "r"][0]
    n = rng.choice(["n", "count"])
    pad = rng.choice(["", "    volatile s32 pad[2];\n"])
    src = (f"s32 f(s32 key) {{\n{pad}    s32 i;\n    s32 {n};\n    s32 v;\n    {n} = tab[k].count;\n    if ({n} != 0) {{\n        v = tab[k].value;\n"
           f"        for (i = 0; i < {n}; i++) {{\n            if (tab[k + i].id == key) {{\n                break;\n            }}\n        }}\n    }}\n    done();\n    return 0;\n}}\n")
    src = src.replace("    }\n    done();", "        sink(v);\n    }\n    done();") if rng.random() < .0 else src
    # the loop has to sit directly inside the guard, with the tail after it
    src = src.replace("        }\n    }\n    done();\n    return 0;\n}", "        }\n    }\n    done();\n    return 0;\n}")
    return src, rows, [index]


def constant_store(rng):
    reg = rng.choice(["$v0", "$v1"])
    other = "$v1" if reg == "$v0" else "$v0"
    d, a = rng.choice([(1, 2), (5, 0), (0x10, 0x20), (300, 7)])
    pad = [(" ", "nop", "nop")] * rng.choice([0, 0, 2])
    bn = (len(pad) + 5) * 4
    rows = pad + [(" ", f"lui {reg}, %hi(flag)", f"lui {reg}, %hi(flag)"), (" ", f"lbu {reg}, %lo(flag)({reg})", f"lbu {reg}, %lo(flag)({reg})"),
                  (" ", f"bnez {reg}, {rng.choice([str(bn), hex(bn)])}", f"bnez {reg}, {bn}"),
                  ("r", f"addiu {reg}, $zero, {d}", f"addiu {other}, $zero, {d}"), ("r", f"addiu {reg}, $zero, {a}", f"addiu {other}, $zero, {a}"),
                  (" ", "lui $at, %hi(dest)", "lui $at, %hi(dest)"), ("r", f"sb {reg}, %lo(dest)($at)", f"sb {other}, %lo(dest)($at)")]
    first = len(pad) + 3
    ty = rng.choice(["u8", "s8", "s32", "u16", "int"])
    ds = rng.choice([str(d), hex(d)])
    src = f"void f(void) {{\n    {ty} t;\n    t = {ds};\n    if (flag == 0) {{\n        t = {a};\n    }}\n    dest = t;\n}}\n"
    return src, rows, [first, first + 1, first + 3]


def mask_divisor(rng):
    n = rng.choice([255, 0xFF, 15])
    a = rng.choice([0, 1, 2])
    reg = f"$a{rng.choice([1, 1, 1, 2])}"
    draft = rng.choice(["$t0", "$t1"])
    pad = [(" ", "nop", "nop")] * rng.randint(0, 2)
    f = len(pad) + 1
    rows = pad + [(" ", f"sw {draft}, 24($sp)", f"sw {draft}, 24($sp)"),
                  (" ", f"andi {reg}, {reg}, {n}", f"andi {draft}, {reg}, {n}"),
                  ("r", f"beqz {reg}, 0x20", f"beqz {draft}, 0x20"), (" ", "addiu $t2, $zero, 100", "addiu $t2, $zero, 100"),
                  ("r", f"div $zero, $t2, {reg}", f"div $zero, $t2, {draft}"), ("r", f"bnez {reg}, 8", f"bnez {draft}, 8"), (" ", "nop", "nop"), (" ", "nop", "nop"), (" ", "nop", "nop"),
                  ("r", f"bne {reg}, $at, 4", f"bne {draft}, $at, 4"), (" ", "nop", "nop")]
    rows[f] = (" ", rows[f][1], rows[f][2])
    # rows[f] is the `andi`; markers of the others as measured
    idx = [f, f + 1, f + 3, f + 4, f + 8]
    params = ", ".join(f"s32 p{i}" for i in range(3))
    p = f"p{reg[-1]}"
    src = (f"void f({params}) {{\n    s32 t;\n    M2C_FIELD(obj, s32 *, 24) = t;\n    t = {p} & {n};\n    if (t != 0) {{\n        M2C_FIELD(obj, s32 *, 16) = (s32) (100 / t);\n"
           f"    }} else {{\n        M2C_FIELD(obj, s32 *, 16) = 100;\n    }}\n}}\n")
    return src, rows, idx


def mode_branches(rng):
    rows = [(" ", "addiu $sp, $sp, -8", "addiu $sp, $sp, -8"),
            ("r", "lbu $a1, 16($v1)", "lbu $a2, 16($v1)"), ("r", "sltiu $v0, $a1, 5", "sltiu $v0, $a2, 5"), (" ", "bnez $v0, 0x3c", "bnez $v0, 0x3c"),
            ("r", "addiu $v0, $zero, 1", "addiu $a1, $zero, 1"), (" ", "addiu $v0, $zero, 7", "addiu $v0, $zero, 7"), ("r", "bne $a1, $v0, 0x3c", "bne $a2, $v0, 0x3c"),
            ("r", "addiu $v0, $zero, 3", "addiu $a1, $zero, 3")] + [(" ", "nop", "nop")] * 7 + [("r", "sw $v0, 20($v1)", "sw $a1, 20($v1)"), (" ", "jr $ra", "jr $ra"), (" ", "nop", "nop")]
    src = ("void f(s32 *base) {\n    u8 mode;\n    s32 result;\n    mode = M2C_FIELD(base, u8 *, 16);\n    result = 1;\n    if (mode >= 5) {\n        result = 3;\n"
           "        if (mode == 7) {\n            sink(base);\n            return;\n        }\n    }\n    M2C_FIELD(base, s32 *, 20) = result;\n}\n")
    return src, rows, [1, 2, 4, 6, 7, 15]


SHAPES = [lookup, constant_store, mask_divisor, mode_branches]
SRC_MUT = [("tab[k].count", "tab[k].cnt"), ("!= 0", "!= 1"), ("100", "101"), ("== 0", "!= 0"), ("t = 3", "t = 4"), ("s32 t;", "volatile s32 t;"), ("M2C_FIELD(obj", "M2C_FIELD(other"),
           ("u8 mode;", "s32 mode;"), ("s32 result;", "u8 result;"), ("return;", "if (x) return;"), ("mode >= 5", "mode >= 6"), ("mode == 7", "mode == 8"), ("sink(base);", "goto out;"),
           ("break;", "continue;"), ("i++", "i += 2"), ("return 0;", "return 1;"), ("done();", "done(); done();"), ("& 255", "& 254"), ("& 15", "& 0xF"), ("s32 p1", "u32 p1"),
           ("dest = t;", "dest = t + 1;"), ("flag == 0", "flag == 1"), ("(s32) (100 / t)", "(s32) (100 / p1)"), ("n = ", "n = 1 + "), ("// ", "/* x */ "), ("{\n", "{ /* c */\n"),
           ("u8 t;", "u8 t, u;"), ("t = 1;", "t = 1; t = 2;")]
ROW_MUT = [lambda r: r[:-1], lambda r: r + [(" ", "nop", "nop")], lambda r: [(m, l.replace("$a1", "$a2"), a) for m, l, a in r],
           lambda r: [(m, l, a.replace("$t0", "$t3")) for m, l, a in r], lambda r: [("r" if m == " " else " ", l, a) if i == 2 else (m, l, a) for i, (m, l, a) in enumerate(r)],
           lambda r: [(m, l.replace("0x20", "0x24"), a) for m, l, a in r], lambda r: [(m, l.replace("bnez", "bne"), a) for m, l, a in r],
           lambda r: [(m, l.replace("0x3c", "0x38"), a) for m, l, a in r], lambda r: [(m, l.replace("$v1", "$v0"), a) for m, l, a in r],
           lambda r: [(m, l.replace("%hi(dest)", "%hi(other)"), a) for m, l, a in r], lambda r: [(m, l.replace("flag", "other"), a) for m, l, a in r],
           lambda r: [(m, l.replace("addiu $t2, $zero, 100", "addiu $t2, $zero, 101"), a) for m, l, a in r], lambda r: [(m, l, a.replace(", 8", ", 12")) for m, l, a in r]]


def args(rng):
    shape = rng.choice(SHAPES)
    src, rows, changed = shape(rng)
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(SRC_MUT)
        src = src.replace(old, new, 1)
    rows = list(rows)
    for _ in range(rng.choice([0, 0, 0, 0, 1])):
        rows = rng.choice(ROW_MUT)(rows)
        if not rows:
            rows = [(" ", "nop", "nop")]
    if rng.random() < .05:
        changed = [c + rng.choice([-1, 1]) for c in changed]
        changed = [max(0, c) for c in changed]
    if rng.random() < .03:
        changed = changed[:-1] or changed
    return [src, "f" if rng.random() < .96 else "g", rng.choice(HEADERS), [list(r) for r in rows], changed]


def python(source, name, header, rows, changed):
    from decomprepair import measured_branch_shapes as m
    from decomprepair.integer_repair_support import view
    part = view(source, name)
    return m.variants(part, name, header, [tuple(r) for r in rows], changed) if part else []


args.python = python
FUNCTIONS = {"measured_branch_shapes.variants": args}
