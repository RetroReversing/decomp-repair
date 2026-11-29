"""Generators for measured_kmc_byte_operations: linked KMC instruction diffs (rows of mark, target, candidate) and C source."""
import random

from decomprepair import measured_kmc_byte_operations as M


def _rows(rng, left, right, pad=0):
    out = []
    n = max(len(left), len(right))
    for i in range(n):
        a = left[i] if i < len(left) else ""
        b = right[i] if i < len(right) else ""
        out.append(("|" if a != b else " ", a, b))
    for _ in range(pad):
        out.append((" ", "nop", "nop"))
    return out


def args(rng):
    ind = "    "
    kind = rng.choice(["table", "table", "clamp", "clamp", "flags", "status", "shared"])
    sym = rng.choice(["D_800E1A70", "gTab"])
    wrong = sym + "_x"
    resolve = []
    header = rng.choice(["", "extern s32 other;\n"])
    name = "func_80001"
    sp = rng.random() < .9
    if kind in ("table", "clamp", "shared"):
        idx = rng.choice(["$a0", "$v0", "$a1"])
        base = rng.choice(["$v0", "$a0", "$v1"])
        if idx == base:
            idx = "$a3"
        if kind == "table":
            left = [f"lui {base}, %hi({sym})", f"addu {base}, {base}, {idx}", f"lbu {base}, %lo({sym})({base})"]
        elif kind == "clamp":
            w, h, c, r = rng.choice([(64, 48, 0, 0), (32, 32, 1, 2), (320, 240, 3, 4)])
            lead, tail = rng.choice([(2, 4), (3, 3), (2, 2)])
            left = ["addiu $sp, $sp, -24", "andi $v0, $a0, 65535", f"sltiu $v0, $v0, {w}", "bnez $v0, 24", "sw $ra, 16($sp)",
                    f"addiu $a0, $zero, {c}", "andi $v0, $a1, 65535", f"sltiu $v0, $v0, {h}", "beql $v0, $zero, 40",
                    f"addiu $a1, $zero, {r}", "andi $v0, $a1, 65535", f"sll $v1, $v0, {lead}", "addu $v1, $v1, $v0",
                    f"sll $v1, $v1, {tail}", "addu $a0, $a0, $v1", "andi $v0, $a0, 65535", f"lui $a0, %hi({sym})",
                    "addu $a0, $a0, $v0", "jal cb", f"lbu $a0, %lo({sym})($a0)", "lw $ra, 16($sp)", "jr $ra", "addiu $sp, $sp, 24"]
            if rng.random() < .15:
                left[rng.randrange(len(left))] = "nop"
            idx, base = "$v0", "$a0"
        else:
            lead, tail, delta = rng.choice([(2, 4, 9), (3, 2, 5), (1, 1, 1)])
            width = ((1 << lead) + 1) << tail
            if rng.random() < .15:
                width += 1
            left = [f"sll $s1, $s2, {lead}", "addu $s1, $s1, $s2", f"sll $s1, $s1, {tail}", "lui $s0, %hi(buf)", "addiu $s0, $s0, %lo(buf)",
                    "move $a0, $s2", "jal prep", "addu $a1, $s1, $s0", f"addiu $s0, $s0, -{delta}", f"lui $a0, %hi({sym})",
                    "addu $a0, $a0, $s2", f"lbu $a0, %lo({sym})($a0)", "addu $a1, $s1, $s0", "jal cons", f"addiu $a2, $zero, {width}"]
            idx, base = "$s2", "$a0"
        right = [f"sll $a2, {idx}, 2", f"lui {base}, %hi({wrong})", f"addu {base}, {base}, $a2", f"lbu {base}, %lo({wrong})({base})"]
        if kind == "shared":
            right = [f"sll $s1, $s2, {lead}", "addu $s1, $s1, $s2", f"sll $s1, $s1, {tail + 2}", "lui $s0, %hi(buf)", "addiu $s0, $s0, %lo(buf)",
                     "move $a0, $s2", "jal prep", "addu $a1, $s1, $s0", f"addiu $s0, $s0, -{delta * 4}", f"lui $a0, %hi({wrong})",
                     "addu $a0, $a0, $s2", f"lbu $a0, %lo({wrong})($a0)"]
            right = [f"sll $s1, $s1, {tail + 2}", f"addiu $s0, $s0, -{delta * 4}", f"lui $a0, %hi({wrong})", "addu $a0, $a0, $s2",
                     f"lbu $a0, %lo({wrong})($a0)", f"sll $a2, $s2, 2"]
            right = [f"lui $a0, %hi({wrong})", "addu $a0, $a0, $a3", f"lbu $a0, %lo({wrong})($a0)", "sll $a3, $s2, 2"]
        right_rows = right
        resolve = [[sym, 100], [wrong, 103 if rng.random() < .9 else 104]]
        rows = _rows(rng, left, [], 0)
        # candidate lines go in rows with an empty target side so the shift check can see them
        rows = _rows(rng, left, [], 0)
        cand = []
        if kind == "shared":
            cand = [f"sll $s1, $s1, {tail + 2}", f"addiu $s0, $s0, -{delta * 4}"]
            left_rows = left
            rows = []
            for i, l in enumerate(left):
                r = ""
                if l == f"sll $s1, $s1, {tail}":
                    r = f"sll $s1, $s1, {tail + 2}"
                if l == f"addiu $s0, $s0, -{delta}":
                    r = f"addiu $s0, $s0, -{delta * 4}"
                if l.startswith("lui $a0, %hi("):
                    r = f"lui $a0, %hi({wrong})"
                if l.startswith("lbu $a0"):
                    r = f"lbu $a0, %lo({wrong})($a0)"
                if l == "addu $a0, $a0, $s2":
                    r = "addu $a0, $a0, $a3"
                rows.append(("|" if r and r != l else " ", l, r or l))
            rows.append(("|", "", f"sll $a3, $s2, 2"))
            rows.append(("|", "", f"lui {base}, %hi({wrong})"))
            rows.append(("|", "", f"addu {base}, {base}, $a3"))
            rows.append(("|", "", f"lbu {base}, %lo({wrong})({base})"))
        else:
            rows = [(m, a, b) for m, a, b in _rows(rng, left, [])]
            rows.append(("|", "", f"sll $a2, {idx}, 2"))
            rows.append(("|", "", f"lui {base}, %hi({wrong})"))
            rows.append(("|", "", f"addu {base}, {base}, $a2"))
            rows.append(("|", "", f"lbu {base}, %lo({wrong})({base})"))
        while len(rows) < 12:
            rows.append((" ", "nop", "nop"))
        if kind == "clamp":
            e = f"extern M2C_UNK {sym};\n"
            src = (e + f"void {name}(s32 a, s32 b) {{\n{ind}s32 col;\n{ind}s32 row;\n{ind}col = a;\n{ind}row = b;\n"
                   f"{ind}if ((u32) (col & 0xFFFF) >= {w}) {{\n{ind*2}col = {c};\n{ind}}}\n"
                   f"{ind}if ((u32) (row & 0xFFFF) >= {h}) {{\n{ind*2}row = {r};\n{ind}}}\n"
                   f"{ind}cb(*(&{sym} + ((col + ((row & 0xFFFF) * {((1 << lead) + 1) << tail})) & 0xFFFF)), row);\n}}\n")
            if rng.random() < .3:
                src = src.replace(f"void {name}(s32 a, s32 b)", f"void {name}(s32 a, s32 c)", 1)
        elif kind == "shared":
            src = (f"extern M2C_UNK {sym};\nextern M2C_UNK buf;\nvoid {name}(s32 i) {{\n{ind}s32 stride;\n{ind}stride = i * {width};\n"
                   f"{ind}prep(i, stride + &buf);\n{ind}cons(*(&{sym} + i), stride + (&buf - {delta}), {width});\n}}\n")
        else:
            ix = rng.choice(["i", "i + 1", "(i)", "i; x"])
            src = (f"extern {rng.choice(['M2C_UNK', 's32', 'u16'])} {sym};\nvoid {name}(s32 i) {{\n{ind}s32 x;\n"
                   f"{ind}x = *(&{sym} + {ix});\n{ind}go(x, ({'i * 16'}) + &buf2, 16);\n}}\n")
            if rng.random() < .4:
                src = src.replace("go(x, (i * 16) + &buf2, 16)", "go(x, (i * 16) + &buf2, 16)")
                src = f"extern M2C_UNK buf2;\n" + src
                rows.append(("|", "", "sll $a1, $a1, 6"))
                rows.insert(0, ("|", "sll $a1, $a1, 4", "sll $a1, $a1, 6"))
                rows.append((" ", "lui $v0, %hi(buf2)", "lui $v0, %hi(buf2)"))
                rows.append((" ", "addiu $a2, $zero, 16", "addiu $a2, $zero, 16"))
        return [src, name if sp else "other", header, rows, resolve]
    if kind == "flags":
        reg_t, reg_c = ("a1", "a2") if rng.random() < .9 else ("a1", "a1")
        off, op, val = rng.choice([(8, "andi", 254), (4, "ori", 1), (12, "ori", 128)])
        call = "setf"
        pre = ["lui $v1, %hi(obj)", "lw $v1, %lo(obj)($v1)", "{L}lbu $%s, %d($v1)" % ("{R}", off), "move $s0, $v0", "move $a0, $s0",
               f"{op} $%s, $%s, {val}", "move $a1, $a2", f"jal {call}", "sb $%s, " + f"{off}($v1)"]

        def lines(reg, move):
            out = ["lui $v1, %hi(obj)", "lw $v1, %lo(obj)($v1)", f"lbu ${reg}, {off}($v1)", "move $s0, $v0", "move $a0, $s0",
                   f"{op} ${reg}, ${reg}, {val}"]
            if move:
                out.append("move $a1, $a2")
            out += [f"jal {call}", f"sb ${reg}, {off}($v1)"]
            return out
        left, right = lines(reg_t, False), lines(reg_c, True)
        rows = _rows(rng, left, right, 4)
        opch = "&" if op == "andi" else "|"
        if rng.random() < .15:
            opch = "|" if opch == "&" else "&"
        mask = rng.choice([str(val), hex(val), f"{val}U", "0x1FF"])
        src = (f"void {name}(void *obj, int x) {{\n{ind}u8 flag;\n{ind}flag = M2C_FIELD(obj, u8 *, {off}) {opch} {mask};\n"
               f"{ind}M2C_FIELD(obj, u8 *, {off}) = flag;\n{ind}{call}(x, flag);\n}}\n")
        src = src.replace("obj", "obj")
        left = [l.replace("(obj)", "(obj)") for l in left]
        return [src, name if sp else "other", header, rows, []]
    mode = rng.choice([2, 3])
    gate = "gate"
    st = "stat"
    left = [f"lui $v1, %hi({gate})", f"lbu $v1, %lo({gate})($v1)", f"addiu $v0, $zero, {mode}", "bne $v1, $v0, 44", "addiu $a1, $zero, 1",
            f"lui $v0, %hi({st})", f"lh $v0, %lo({st})($v0)", "sltu $v0, $zero, $v0", "andi $v1, $a0, 255", "slt $v0, $v0, $v1",
            "xori $a1, $v0, 1", "jr $ra", "andi $v0, $a1, 255"]
    if rng.random() < .1:
        left[rng.randrange(len(left))] += " "
    right = list(left)
    right[7] = "" if rng.random() < .85 else "sltu $v0, $zero, $v0"
    rows = [("|" if a != b else " ", a, b) for a, b in zip(left, right)]
    if rng.random() < .1:
        rows = [(" ", a, b) for a, b in zip(left, right)]
    modes = rng.choice([str(mode), hex(mode), str(mode + 1)])
    src = (f"extern u8 {gate};\nextern s16 {st};\ns32 {name}(s32 arg) {{\n{ind}s32 res;\n{ind}res = 1;\n{ind}if ({gate} == {modes}) {{\n"
           f"{ind*2}res = ({st}) >= (arg & 0xFF);\n{ind}}}\n{ind}return res & 0xFF;\n}}\n")
    if rng.random() < .1:
        src = src.replace("s32 arg", "s32 other_arg", 1)
    return [src, name if sp else "other", header, rows, []]


def wrapper(source, name, header, rows, resolve):
    table = {k: v for k, v in resolve}
    fn = (lambda s: table.get(s)) if resolve else None
    return M.variants(source, name, header, [tuple(r) for r in rows], fn)


FUNCTIONS = {"measured_kmc_byte_operations.variants": args}
WRAPPERS = {"measured_kmc_byte_operations.variants": wrapper}
