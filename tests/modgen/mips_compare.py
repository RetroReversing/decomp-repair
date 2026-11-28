"""Generators for mips_compare (tests/module_diff.py); `leaf_case` is shared by the other fixed CP0 leaf modules."""
NAMES = ["func_80001000", "osSetCompare", "_x", "a1", "9bad", "", "has space", "x-y", "café", "fé"]


def leaf_case(rng, words, near=()):
    """(asm, name, registered) mostly the real leaf `words`, with one random fault now and then."""
    ws = list(words)
    if rng.random() < .25:
        ws = list(rng.choice(near)) if near and rng.random() < .5 else [w ^ (1 << rng.randint(0, 31)) if rng.random() < .3 else w for w in ws]
    if rng.random() < .1:
        ws = ws[:-1] if rng.random() < .5 else ws + [0]
    pc = rng.choice([0x80001000, 0x1000, 0, 0xFFFFFFFC, 0x1234567890123456789012345678901234])
    rows = []
    for i, w in enumerate(ws):
        p = pc + 4 * i
        if rng.random() < .06:
            p += rng.choice([4, -4, 8])
        rows.append("/* %X %s %08X */  %s" % (rng.randint(0, 0xFFFF), format(p, rng.choice(["X", "x", "08X"])), w & 0xFFFFFFFF,
                                            rng.choice(["mtc0 $a0, $11", "jr $ra", "nop", "", "mfc0 $v0, $12"])))
    if rng.random() < .8:
        rows.insert(0, "glabel " + rng.choice(["func_80001000", "x", "9"]))
    if rng.random() < .3:
        rows.append("endlabel func_80001000")
    if rng.random() < .1:
        rows.insert(rng.randint(0, len(rows)), rng.choice(["# comment", ".word 0", "glabel", "/* zz */", "jr $ra"]))
    if rng.random() < .15:
        rows.insert(rng.randint(0, len(rows)), rng.choice(["", "   ", "\x0b", "\x85", " "]))
    asm = rng.choice(["\n", "\n", "\r\n", "\n\n", "\r", "\x0c"]).join(rows) + rng.choice(["", "\n", "  \n"])
    if rng.random() < .05:
        asm = ""
    return [asm, rng.choice(NAMES) if rng.random() < .3 else "func_80001000", rng.random() < .85]


def candidate(rng):
    return leaf_case(rng, [0x40845800, 0x03e00008, 0], [[0x40024800, 0x03e00008, 0], [0x40845800, 0x03e00008, 0, 0]])


FUNCTIONS = {"mips_compare.header": lambda rng: [], "mips_compare.candidate": candidate}
