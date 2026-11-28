"""Generators for measured_kmc_event_field_order.variants (tests/module_diff.py): two disjoint event fields stored in the wrong order."""


def noise(rng):
    return rng.choice(["nop", "addiu $sp, $sp, -0x18", "sw $ra, 0x14($sp)", "lw $a0, 0x10($a1)", "jr $ra", "li $a1, 0x00ff"])


def variants(rng):
    lit = rng.choice([1, 5, 0x20, 100])
    word = rng.choice([4, 8, 12, 16])
    half = rng.choice([0, 2, 6, 8, 12, 20, 16]) if rng.random() < .9 else word
    n = rng.randint(30, 45) if rng.random() < .93 else rng.choice([29, 46])
    r = [(" ", noise(rng), noise(rng)) for _ in range(n)]
    at = rng.randint(0, n - 4)
    seq = ["addiu $v0, $zero, %d" % lit, "sh $v0, %d($a2)" % half, "andi $v0, $s2, 255", "sw $v0, %d($a2)" % word]
    if rng.random() < .05:
        seq[0] = "addiu $v0, $zero, 0x%x" % lit
    for i, line in enumerate(seq):
        r[at + i] = (" ", line, line)
    if rng.random() < .93:
        r[(at + 5) % n] = ("r", "andi $v0, $s2, 255", "")
    if rng.random() < .93:
        r[(at + 7) % n] = ("r", "sw $v0, %d($a2)" % word, "")
    # the source's field offsets agree with the target most of the time
    sw, sh, sl = (word, half, lit) if rng.random() < .92 else rng.choice([(word + 4, half, lit), (word, half + 2, lit), (word, half, lit + 1)])
    num = lambda v: rng.choice([str(v), hex(v)]) if rng.random() < .2 else str(v)
    first = "M2C_FIELD(b, s32 *, %s) = (s32) (c & 0xFF);" % num(sw)
    second = "M2C_FIELD(b, s16 *, %s) = %s;" % (num(sh), num(sl))
    if rng.random() < .03:
        second = second.replace("(b,", "(q,")
    arg = "c" if rng.random() < .97 else "d"
    sig = rng.choice(["void func(void *a, void *b, s32 c)", "void func(void *a, void *b, s32 c)", "void func(void *a, void *b, u32 c)", "void func(void *a, s32 c)"])
    vol = "    volatile int v;\n" if rng.random() < .05 else ""
    src = "%s\n{\n%s    %s\n    %s\n}\n" % (sig, vol, first, second)
    if arg == "d":
        src = src.replace("(c &", "(d &")
    return [src, "func" if rng.random() < .97 else "nope", "", r]


FUNCTIONS = {"measured_kmc_event_field_order.variants": variants}
