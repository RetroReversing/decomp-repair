"""Generators for narrow_store_width (tests/module_diff.py): m2c word stores of narrowed values, constant word stores and round-trip holds,
with target assembly storing `sh`/`sb` at some of the offsets."""

OFFS = ["0x40", "0x28", "16", "0x10", "8", "0X44", "010"]
ASM_LINES = ["/* 1 */ sh $t0, 0x40($a0)", "sb $t1, 0x28($a0)", "sh $t0, 16($a0)", "sb $zero, 0x10($a1)", "sh $v0, -0x8($sp)", "sw $t0, 0x40($a0)", "sra $t0, $t0, 16",
             "sh $t0, 8($a0)", "seh $v0, $v0", "sb $v1, 0X44($a0)", "nop", "sh $a0, 010($a1)"]
WIDE = ["s32", "u32", "int", "unsigned int", "unsigned"]
NARROW = ["s16", "u16", "s8", "u8"]


def store(rng):
    return f"*(({rng.choice(WIDE)} *) (((char *) {rng.choice(['rec', 'p'])}) + {rng.choice(OFFS[:6])})) = ({rng.choice(NARROW)}) {rng.choice(['value', 'x + 1', '(s32) f'])};"


def const(rng):
    return f"*(({rng.choice(WIDE)} *) (((char *) rec) + {rng.choice(OFFS[:6])})) = {rng.choice(['0x80', '7', '0x1234', '300', '0xFFFFu', '70000'])};"


def hold(rng):
    n, e = rng.choice(NARROW), rng.choice(["f", "f * 2.0f", "a + b"])
    off = rng.choice(OFFS[:6])
    n2 = n if rng.random() < .9 else rng.choice(NARROW)
    return f"v = ({n}) ((s32) {e});\n    *(({n2} *) (((char *) rec) + {off})) = ({n2}) ((s32) {e});"


def args(rng):
    body = "\n    ".join(rng.choice([store, store, const, hold])(rng) for _ in range(rng.randint(1, 4)))
    src = f"void f(char *rec, int value) {{\n    s32 v;\n    {body}\n    foo(v);\n}}\n"
    asm = "\n".join(rng.choice(ASM_LINES[:-1] if rng.random() < .97 else ASM_LINES) for _ in range(rng.randint(0, 5)))
    return [src, rng.choice(["f"] * 19 + ["g"]), asm]


FUNCTIONS = {"narrow_store_width.variants": args}
