"""Generators for mips_entry_loops (tests/module_diff.py): spimdisasm listings of the scan and poll loops (the tests' shapes),
with random changes to the words, the branch target, the delay slot, the byte, the registers' spelling and the names."""


def listing(rows, start):
    out = ["glabel scan"]
    for i, (word, text) in enumerate(rows):
        out.append(f"/* {i * 4:02X} {start + i * 4:08X} {word:08X} */ {text}")
    return "\n".join(out) + "\n"


def case(rng):
    start = rng.choice([0x80002000, 0x80003000, 0x80010000, 0xFFFFFFF0])
    scan = rng.random() < .5
    byte = rng.choice([0x3F, 0x3F, 0x20, 0x7F, 0x80, 0x00, 0x41])
    sym = rng.choice(["flag", "gFlag", "poll"])
    label = rng.choice(["scan", "scan", "scan", ".L%08X" % start, ".L%08x" % start, ".L80000000", "other", "poll"])
    if scan:
        delta = -6
        if rng.random() < .1:
            delta = -5
        br = 0x54400000 | (delta & 0xFFFF)
        bytetext = rng.choice([f"0x{byte:X}", f"0x{byte:x}", str(byte)])
        rows = [(0x80820000, rng.choice(["lb $v0, ($a0)", "lb $v0, 0($a0)", "lb $2, ($4)", "lb $v0, 1($a0)"])), (0x0085182B, "sltu $v1, $a0, $a1"),
                (0x38420000 | byte if rng.random() > .1 else 0x38420001, f"xori $v0, $v0, {bytetext}"),
                (0x0002102B, "sltu $v0, $zero, $v0"), (0x00431024, "and $v0, $v0, $v1"), (br, f"bnel $v0, $zero, {label}"),
                (0x24840001, rng.choice(["addiu $a0, $a0, 1"] * 8 + ["nop", "addiu $a0, $a0, 2"])), (0x03E00008, "jr $ra"),
                (0x00801021, "addu $v0, $a0, $zero")]
    else:
        delta = -3
        if rng.random() < .1:
            delta = -2
        br = 0x14400000 | (delta & 0xFFFF)
        rows = [(0x3C028001, f"lui $v0, %hi({sym})"), (0x8C424000, f"lw $v0, %lo({sym})($v0)"),
                (br, f"bnez $v0, {label}"), (0, "nop"), (0x03E00008, "jr $ra"), (0, rng.choice(["nop"] * 8 + ["addiu $v0, $zero, 1"]))]
    r = rng.random()
    if r < .06:
        rows = rows[:-1]
    elif r < .1:
        rows = rows + [(0, "nop")]
    elif r < .13:
        rows = [(w, t.replace("$v0", "$2") if "bnel" in t or "bnez" in t else t) for w, t in rows]
    asm = listing(rows, start)
    if rng.random() < .08:
        asm = asm.replace(f"{start + 4:08X}", f"{start + 8:08X}", 1)
    if rng.random() < .05:
        asm = asm.replace("/* 04 ", "/* 04 ", 1).replace("nop", "nop # c")
    return asm, sym, label


def gen_applies(rng):
    return [case(rng)[0]]


def gen_candidate(rng):
    asm, sym, label = case(rng)
    name = rng.choice([label, label, label, "scan", "poll", "1bad", "f"])
    header = rng.choice([""] * 6 + [f"extern s32 {sym};", f"void {name}(void);", f"void {name} (int);", f"s32 {name}x(void);"])
    return [asm, name, header]


FUNCTIONS = {"mips_entry_loops.applies": gen_applies, "mips_entry_loops.candidate": gen_candidate}
