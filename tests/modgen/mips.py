"""Generators for mips (tests/module_diff.py): instruction words, spimdisasm listings, capstone-style rows."""
import sys
import types

from decomprepair import mips

REGS = ["$zero", "$at", "$v0", "$v1", "$a0", "$a1", "$a2", "$a3", "$t0", "$t1", "$t2", "$t3", "$t4", "$s0", "$s1", "$t8", "$t9", "$sp", "$ra", "$f0", "$f12"]


def R(rs, rt, rd, sh, f):
    return (rs << 21) | (rt << 16) | (rd << 11) | (sh << 6) | f


def I(op, rs, rt, imm):
    return (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)


def word(rng):
    """One instruction word from the families asm_reason and boundary_reason tell apart."""
    k = rng.random()
    r = lambda: rng.randint(0, 31)
    if k < .12:
        return R(r(), r(), r(), rng.randint(0, 31), rng.choice([0, 2, 3, 4, 6, 7, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x2A, 0x2B, 0x2D, 0x18, 0x19, 0x1A, 0x10, 0x12, 0x30, 0x34, 0x0D, 0x0F, 0x38, 0x3C, 0x1E]))
    if k < .4:
        return I(rng.choice([8, 9, 10, 11, 12, 13, 14, 15, 0x18, 0x19, 0x20, 0x21, 0x23, 0x24, 0x25, 0x28, 0x29, 0x2B, 0x37, 0x3F, 0x1F, 0x2A]), r(), r(), rng.randint(0, 0xFFFF))
    if k < .55:
        return I(rng.choice([4, 5, 6, 7, 0x14, 0x15, 0x16, 0x17, 1]), r(), rng.choice([r(), 1, 0x11, 0x10, 0, 2, 3]), rng.randint(-6, 6))
    if k < .62:
        return rng.choice([2, 3]) << 26 | rng.randint(0, 0x3FFFFFF)
    if k < .7:
        return R(rng.choice([8, 9]) if False else r(), 0, r(), 0, rng.choice([8, 9]))
    if k < .8:
        return (0x11 << 26) | (rng.choice([0, 1, 2, 4, 5, 6, 8, 0x10, 0x11, 0x15]) << 21) | (r() << 16) | (r() << 11) | (r() << 6) | rng.choice([0, 8, 9, 0xA, 0xB, 0x25, 0x20, 1])
    if k < .85:
        return (rng.choice([0x10, 0x12, 0x2F, 0x30, 0x38, 0x31, 0x39, 0x32, 0x3A, 0x18, 0x1B, 0x34, 0x35, 0x36]) << 26) | rng.randint(0, 0x3FFFFFF)
    if k < .9:
        return R(0, 0, 0, 0, 0)
    return rng.getrandbits(32)


def function_code(rng):
    """A function: a frame, an optional run of words, a return and its delay slot."""
    out = []
    if rng.random() < .7:
        out.append(I(9, 29, 29, -rng.choice([8, 0x18, 0x20])))
    n = rng.choice([0, 1, 2, 4, 8, 20, 70])
    for _ in range(rng.randint(0, n)):
        out.append(word(rng) if rng.random() < .7 else rng.choice([
            I(9, 4, 2, 4), I(0x23, 4, 8, 0), I(0x2B, 29, 16, 0x10), I(0x2B, 29, 8, 0x14), R(8, 9, 10, 0, 0x21), I(0xF, 0, 1, 0x8000),
            R(0, 0, 0, 0, 0), I(0x0F, 0, 8, 0x4000), R(4, 5, 2, 0, 0x2A), I(0x11 if False else 0x31, 29, 12, 4)]))
    if rng.random() < .8:
        out += [mips.JR_RA, rng.choice([0, 0, I(9, 0, 2, 1), R(0, 0, 0, 0, 0)])]
    if rng.random() < .15:
        out += [0] * rng.randint(1, 4)
    if rng.random() < .05:
        out = [0] * rng.randint(0, 5)
    return out


def to_bytes(words, rng, big):
    raw = b"".join(w.to_bytes(4, "big" if big else "little") for w in (x & 0xFFFFFFFF for x in words))
    if rng.random() < .04:
        raw += bytes(rng.randint(0, 3) for _ in range(rng.randint(1, 3)))
    return raw


def asm_reason(rng):
    big = rng.random() < .6
    code = to_bytes(function_code(rng), rng, big)
    return [code, big, rng.random() < .3, rng.choice(["", "", "VU0"]), rng.choice(["", "", "allegrex"])]


def asm_reason_python(code, big, eabi, cop2, cpu):
    from decomprepair import mips_handwritten
    saved = mips_handwritten.reason
    mips_handwritten.reason = lambda body: None
    try:
        return mips.asm_reason(bytes(code), big, eabi=eabi, cop2=cop2, cpu=cpu)
    finally:
        mips_handwritten.reason = saved


def boundary(rng):
    big = rng.random() < .8
    words = function_code(rng) if rng.random() < .5 else [word(rng) for _ in range(rng.randint(1, 30))]
    if rng.random() < .4:  # a clean function with a branch and its slot
        words = [I(9, 29, 29, -8), I(5, 4, 0, 2), 0, I(9, 0, 2, 1), mips.JR_RA, 0]
        if rng.random() < .5:
            words[1] = I(4, 0, 0, rng.randint(-3, 5))
        if rng.random() < .3:
            words = words[:-1]
    return [to_bytes(words, rng, big) if rng.random() > .02 else b"", big]


def hexs(rng, n=8, upper=True):
    return "".join(rng.choice("0123456789ABCDEF" if upper else "0123456789abcdef") for _ in range(n))


def listing_line(rng, w=None):
    w = rng.getrandbits(32) if w is None else w
    kind = rng.random()
    if kind < .5:
        body = rng.choice(["addiu $a0, $a0, 4", "jal func_80001000", "lw $v0, 0x10($sp)", "nop", "ctc2 $t0, $1", "lwc2 $2, 0($a0)", "jr $ra", "mtc2 $t0, $4"])
        return "/* %s %s %s */  %s" % (hexs(rng, rng.randint(1, 6)), hexs(rng, 8), "%08X" % w, body)
    if kind < .65:
        return "/* %s %s %s */  %s" % (hexs(rng, 4), hexs(rng, 8), "%016X" % rng.getrandbits(64), rng.choice([".double 0.5", ".dword 0x12", ".doubleX 1", ".word 1", ".dword", ".double"]))
    if kind < .8:
        return "/* %s %s %s */%s%s" % (hexs(rng, 3), hexs(rng, 8), "%08X" % w, rng.choice(["", " ", "\t", "  "]), rng.choice(["nop", ""]))
    return rng.choice(["", "glabel func_80001000", "    ", "# note", ".section .text", "/* x */ nop", "endlabel func"])


def listing(rng):
    cop2 = lambda: (0x12 << 26) | rng.getrandbits(26)
    lines = []
    for _ in range(rng.randint(0, 8)):
        l = listing_line(rng, cop2() if rng.random() < .4 else None)
        if rng.random() < .1:
            l = "  " + l
        lines.append(l)
    sep = rng.choice(["\n", "\n", "\n", "\r\n", "\x0b", "\n\n", " "])
    return sep.join(lines) + rng.choice(["", "\n"])


def text_with_listing(rng):
    return [listing(rng), rng.random() < .5]


def register_text(rng):
    lines = []
    for _ in range(rng.randint(0, 6)):
        reg = lambda: "$" + str(rng.choice([0, 4, 31, 32, 5, 12, 99, "007", "000", "099", 1]))
        lines.append(rng.choice([
            "addu {0}, {1}, {2}", "lw {0}, 0x10({1})", "mfc0 {0}, {1}", "mtc0 {0}, $12 # {1}", "dmfc0 {0}, {1} # {2}", "ctc1 {0}, {1}", "cfc2 {0}, {1}",
            "# {0} {1}", "  jr $31", "glabel x {0}", "mfc1 {0}, $f{1}", ".word {0}", "nop", "mtc0 {0}", "mfc0 {0} {1}", "/* c */ add {0}, {2}", "%hi($1)", "j {0}x",
        ]).format(reg(), reg(), reg()))
    sep = rng.choice(["\n", "\n", "\r\n", "\r", "\x0b", " "])
    return [sep.join(lines) + rng.choice(["", "\n", sep])]


def normalize(rng):
    out = []
    for _ in range(rng.randint(0, 5)):
        out.append(rng.choice([
            "lw   $v0, 0x10($sp)", "addiu $a0,  $a0, -0x20", "lui $at, 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFF", "ori $t0, $t0, 0x00", "j  0x80001000 # 0xbeef",
            "%hi(D_0x1234)", "x0x12", "  mov \t0X12", "-0x0", "-0x1F", "a-0x10", "0x1G", "0x", "-0x", "lw $v0, -0x8000($a0)", " nop  0x10",
            "addiu $a0, 0٣", "beq 0x7F, 0xff", "0x_1", "(0x12)", "0xdeadBEEFcafe0123456789abcdef",
        ]))
    return [out]


def call_assembly(rng):
    callee = rng.choice(["func_80001000", "osSetIntMask", "foo_80ABCDEF", "bar_1234", "a.b", "fn+x", "name_8000100G", ""])
    rows = []
    for _ in range(rng.randint(0, 10)):
        arg = rng.choice(["$a0", "$a1", "$a2", "$a3", "$t0", "$v0"])
        rows.append(rng.choice([
            f"addiu {arg}, $sp, 0x10", f"lw {arg}, 4($v0)", f"move {arg}, $s0", "lui $a0, 0x8000", f"/* 10 80000000 00000000 */ or {arg}, $zero, $zero",
            "beqz $v0, .L80001010", "bnez $a0, .L80001010", "b .L8000", "jal func_80002000", "jalr $t9", "jr $ra", "j .L1", "bgezal $v0, f", "break", "nop", "beql $v0, $zero, .L1",
            "sw $a0, 0($sp)", f"addu {arg},$a0,$a1", "  ", "/* only comment */", "bc1f .L2", "bltzal $a0, f", "jr $t9",
        ]))
    pos = rng.randint(0, len(rows))
    rows.insert(pos, rng.choice([f"jal {callee}", f"jal func_{callee[-8:]}", f"/* 0 1 2 */ jal {callee}", f"jalr {callee}", f"jal {callee}x", f"xjal {callee}"]))
    if rng.random() < .3:
        rows.insert(rng.randint(0, len(rows)), f"jal {callee}")
    for _ in range(rng.randint(0, 3)):
        rows.insert(min(len(rows), pos + 1 + rng.randint(0, 2)), rng.choice(["addiu $a1, $zero, 3", "lw $a3, 0($t0)", "nop"]))
    sep = rng.choice(["\n", "\n", "\r\n", "\x0b"])
    return ["".join(r + sep for r in rows) if rng.random() < .8 else sep.join(rows), callee]


def code_before(rng):
    n = rng.choice([4, 16, 64, 300, 700])
    words = []
    for _ in range(n):
        words.append(rng.choice([mips.JR_RA, 0, 0x80000000 | rng.getrandbits(31), rng.getrandbits(31), I(9, 29, 29, -8)]) if rng.random() < .5 else rng.getrandbits(31))
    big = bytearray(b"".join(w.to_bytes(4, "big") for w in words))
    if rng.random() < .1:
        big += b"\x00\x01"
    start = rng.randrange(0, len(words)) * 4 if rng.random() < .9 else rng.randint(0, len(big) + 8)
    floor = rng.choice([0, 0, 4, max(0, start - 64), start - 4 * rng.randint(0, 40), start]) if True else 0
    return [bytes(big), max(start, 0), max(floor, 0)]


def code_before_python(rom, start, floor):
    fake = types.ModuleType("rabbitizer")

    class Instruction:
        def __init__(self, word, *a):
            self.word = word

        def isValid(self):
            return self.word & 0x80000000 == 0
    fake.Instruction = Instruction
    saved = sys.modules.get("rabbitizer")
    sys.modules["rabbitizer"] = fake
    try:
        return mips.code_before(bytes(rom), start, floor)
    finally:
        if saved is None:
            del sys.modules["rabbitizer"]
        else:
            sys.modules["rabbitizer"] = saved


class Row:
    def __init__(self, m, o):
        self.mnemonic, self.operands = m, o


def built_floats_python(rows):
    return mips.built_floats([Row(m, o) for m, o in rows])


def float_rows(rng):
    rows = []
    for _ in range(rng.randint(0, 8)):
        reg = rng.choice(["$at", "$t0", "$v0"])
        k = rng.random()
        if k < .4:
            rows.append(["lui", f"{reg}, {rng.choice(['0x42f0', '0x3f80', '0', '-1', '0X40', '%hi(sym)', ' 0x1_0', '010', '00', '0b11', '0o7', '0x', '1e3', '٣', '+0x2'])}"])
        elif k < .6:
            r2 = reg if rng.random() < .8 else "$t1"
            rows.append(["ori", f"{r2}, {r2}, {rng.choice(['0x2000', '0', '5', '-1', 'zz', '%lo(a)', '0x1f'])}"])
        elif k < .85:
            rows.append(["mtc1", f"{reg}, $f{rng.randint(0, 20)}"])
        else:
            rows.append([rng.choice(["nop", "lw", "addiu", "mtc1x"]), rng.choice(["", f"{reg}, 4($a0)", f"{reg},"])])
    return [rows]


def hint_row(rng):
    reg = lambda: rng.choice(["$v0", "$a0", "$t0", "$zero", "$s1"])
    k = rng.random()
    if k < .15:
        return rng.choice(["move $v0, $zero", f"addiu {reg()}, $zero, {rng.choice(['1', '0x10', '-5', '0', '010', 'x', '2_0'])}", f"ori $v0, $zero, {rng.randint(0, 9)}",
                           f"li $v0, {rng.randint(0, 5)}", "li $v0, 0x7", "li $v0", f"li {reg()}, $zero, 1", "move $v0, $v1", "addiu $v0, $v1, 3"])
    if k < .3:
        a, b, c = reg(), reg(), reg()
        return rng.choice([f"slt {a}, {b}, {c}", f"slt {a}, {c}, {b}", f"sltu {a}, {b}, {c}", f"sltu {a}, {c}, {b}", "slt", "sltu $v0"])
    op = rng.choice(["lb", "lbu", "lh", "lhu", "lw", "lwu", "sb", "sh", "sw", "beq", "bne", "bnez", "bc1t", "jal", "jalr", "addu", "addiu", "subu", "and", "andi", "or", "ori",
                     "xor", "sll", "srl", "sra", "srlv", "mult", "multu", "div", "divu", "slt", "sltiu", "nop", "lui", "mfhi", "xori"])
    return op + rng.choice(["", f" {reg()}, 0x10({reg()})", f" {reg()}, {reg()}, {reg()}", " $v0, $v1, 2"])


def hint(rng):
    a = hint_row(rng)
    b = a if rng.random() < .15 else hint_row(rng)
    return [a, b]


def gen_int(rng):
    return [rng.choice([0, 1, -1, 0x3E00008, 0x27BDFFE8, 0x27BD0010, 0x8FBF0014, 0xFFFFFFFF, 0x0C000400, 0x0BFFFFFF, rng.getrandbits(32), rng.getrandbits(32) | 0xF0000000, -rng.getrandbits(20)])]


def jump(rng):
    return [rng.getrandbits(32), rng.choice([0, 0x80000000, 0x80001000, 0xA0001234, rng.getrandbits(32), 0xFFFFFFFF])]


FUNCTIONS = {
    "mips.normalized_integer_lines": normalize,
    "mips.abi_register_names": register_text,
    "mips.fields": gen_int,
    "mips.signed_immediate": gen_int,
    "mips.jump_target": jump,
    "mips.is_frame": gen_int,
    "mips.jal_targets": lambda rng: [[rng.choice([0x0C000400, 0x0FFFFFFF, rng.getrandbits(32), 0x27BDFFE8]) for _ in range(rng.randint(0, 8))], rng.choice([0x80000000, 0xA0000000, 0])],
    "mips.padding_reason": lambda rng: [rng.choice([b"", bytes(4), bytes(8), bytes(3), b"\0\0\0\1", bytes(12)])],
    "mips.asm_reason": asm_reason,
    "mips.boundary_reason": boundary,
    "mips.prepared_call_arguments": call_assembly,
    "mips.gcc_register_aliases": lambda rng: [rng.choice([-1, 0, 5, 30, 31, 32, 33, 63, 64, rng.randint(-5, 70)])],
    "mips.built_floats": float_rows,
    "mips.edit_hint": hint,
    "mips.is_padding": lambda rng: [rng.choice([b"", bytes(4), b"\0\0\1\0", bytes(7)]), True],
    "mips.raw_cop2": text_with_listing,
    "mips.raw_doubles": text_with_listing,
    "mips.code_before": code_before,
}
WRAPPERS = {
    "mips.asm_reason": asm_reason_python,
    "mips.built_floats": built_floats_python,
    "mips.code_before": code_before_python,
    "mips.padding_reason": lambda code: mips.padding_reason(bytes(code)),
    "mips.is_padding": lambda code, big: mips.is_padding(bytes(code), big),
    "mips.boundary_reason": lambda code, big: mips.boundary_reason(bytes(code), big),
}
