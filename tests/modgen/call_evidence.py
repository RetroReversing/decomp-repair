"""Generators for call_evidence (tests/module_diff.py)."""
from . import common

OPS = ["jal", "jalx", "bal", "bl", "blx", "bleq", "blne.n", "bla", "call", "calll", "callq", "jmp", "j", "b", "JAL", "nop", "jalr", "bne", "beq"]
NAMES = ["func_80001000", "foo", "bar.baz", "_start", "memcpy", "a", "sub_401000"]
OPERANDS = ["{n}", "{n}+0x10", "*{n}", "[{n}]", "$t9", "0x80001000", "80001000", "0x401000", "{n}.L1", "x{n}", ".{n}", "{n}_2", "{n} ; c",
            "{n} # c", "{n} // c", "0x80001000 {n}", "{n}, 0x1f", "0X80001000", "deadbeefx", "123456789", "0x0", "0x{big}"]
PREFIXES = ["", "  ", "\t", "80001000: ", "0x80001000: 0c000400 ", "1f:\t0c 00 04 00  ", "/* 0010 80001000 0C000400 */ ", "zz: ", "401000:\t"]
JUNK = ["/* jal foo */", "# jal foo", "// jal foo", "lw $a0, 0($sp)", "", "/* multi\nline */ jal bar", "addiu $sp, $sp, -8", "foo: nop"]


def line(rng):
    op = rng.choice(OPS)
    n = rng.choice(NAMES)
    operand = rng.choice(OPERANDS).format(n=n, big="f" * rng.choice([1, 8, 40]))
    return rng.choice(PREFIXES) + op + rng.choice([" ", "  ", "\t", ""]) + operand


def direct(rng):
    lines = [line(rng) if rng.random() < .7 else rng.choice(JUNK) for _ in range(rng.randint(0, 5))]
    asm = rng.choice(["\n", "\r\n", "\n\n"]).join(lines)
    if rng.random() < .03:
        asm = None
    names = rng.sample(NAMES, rng.randint(0, 3)) + ([""] if rng.random() < .1 else [])
    address = rng.choice([None, None, 0x80001000, 0x401000, 0, 0x1f, 0xdeadbeef, 0x123456789, -5, 0x80001000])
    return [asm, names, address]


FUNCTIONS = {"call_evidence.direct": direct}
