"""Generators for unsigned_constant_divide (tests/module_diff.py)."""
from .wave3_m_common import func

DIVS = ["1800", "10", "0x64", "3", "2", "8", "100", "7", "1", "0", "0X1f", "255", "1000000", "000", "340282366920938463463374607431768211456"]


def variants(rng):
    lines = []
    for _ in range(rng.randint(0, 4)):
        op = rng.choice(["%", "/", "%=", "/="])
        lines.append("    " + rng.choice(["v = rand() {op} {k};", "x {op} {k};", "y = (a + b) {op}{k} + 1;", "z = a /* {op} 5 */ + b;",
                                          "w = p {op} {k}U;", 'puts("a {op} 7");', "q = a // 3\n    ;", "r = x {op}\n  {k};"]).format(op=op, k=rng.choice(DIVS)))
    src = func(rng, "\n".join(lines))
    if rng.random() < .1:
        src = src.replace("%", "/*", 1)
    asm = rng.choice(["", "multu $a0, $v0\n", "divu $zero, $a0, $v0\n", "mult $a0, $v0\n", "xdivu $a0\n", "sltu $v0, $zero, $v0\n", "multu\n"])
    return [src, "func_80001234" if rng.random() < .95 else "nothere", asm if rng.random() < .97 else ""]


FUNCTIONS = {"unsigned_constant_divide.variants": variants}
