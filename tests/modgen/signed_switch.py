"""Generators for signed_switch (tests/module_diff.py): switches over plain, member, cast and compound operands, with case
labels that are small, hex, suffixed, big, named or zero-padded."""


def variants(rng):
    labels = ["0", "1", "2", "3", "0x4", "5u", "7UL", "0X8", "2147483647", "2147483648", "0x80000000", "FOO", "-1", "010", "00", "'a'"]
    weights = [3] * 8 + [1] * 8
    ops = ["state", "p->state", "p . q -> r", "(s32) x", "(u32) x", "(int)x", "( s16 ) y", "(signed char) z", "(signed) z", "a + b", "f(x)",
           "*p", "(x)", "p->a[2]", "x & 3", "(unsigned) x"]
    parts = ["void f(void) {"]
    for _ in range(rng.choice([1, 1, 2, 3, 6])):
        op = rng.choice(ops)
        cases = []
        for _ in range(rng.choice([1, 2, 3, 4])):
            lab = rng.choices(labels, weights)[0]
            if rng.random() < .1 and lab in ("010",):
                lab = "1"
            cases.append(f"    case {lab}: x = 1; break;")
        if rng.random() < .3:
            cases.append("    default: break;")
        gap = rng.choice([" ", "", " /* c */ ", "\n"]) if rng.random() < .2 else " "
        if rng.random() < .06:
            gap = " junk "
        parts.append(f"  switch ({op}){gap}{{\n" + "\n".join(cases) + "\n  }")
    parts.append("}")
    src = "\n".join(parts) + "\n"
    asm = rng.choice(["", "", "slti $v0, $a0, 2", "beq $v0, $v1, 4", "sltiu $v0, $a0, 2"])
    return [src, rng.choice(["f"] * 20 + ["g"]), asm]


FUNCTIONS = {"signed_switch.variants": variants}
