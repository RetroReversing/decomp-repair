"""Generators for unsigned_switch_repairs (tests/module_diff.py): switch statements on signed and unsigned operands with varied case labels."""

OPERANDS = ["arg1", "x", "p->kind", "(s32)a", "a + 1", "(u32)x", "(u8) y", "( unsigned int )z", "*q", "arr[i]", "  v  ", "f(1, 2)", "", "(unsigned)w", "u8x"]
LABELS = ["0", "1", "2", "3", "0x10", "7u", "9UL", "0X1F", "100", "0xFFFFFFFF", "0x80000000", "-1", "FOO", "'a'", "1 + 2", "2147483647", "2147483648", "00", "010"]


def switch(rng):
    labels = rng.sample(LABELS[:9] if rng.random() < .8 else LABELS, rng.randint(0, 4))
    if "010" in labels and rng.random() < .8:
        labels.remove("010")
    cases = "".join(f"    case {l}:{rng.choice([chr(32), chr(10) + '        '])}g({i});\n        break;\n" for i, l in enumerate(labels))
    gap = rng.choice([" ", "", "\n    ", " /* c */ "])
    return f"switch ({rng.choice(OPERANDS)}){gap}{{\n{cases}    default:\n        break;\n    }}"


def source(rng):
    sws = "\n    ".join(switch(rng) for _ in range(rng.randint(1, 6)))
    pre = rng.choice(["", "", "int z;\n", "// switch (x) { case 1: }\n"])
    return pre + "void f(s32 arg1) {\n    " + sws + "\n}" + rng.choice(["", "\n"])


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"unsigned_switch_repairs.variants": args}
