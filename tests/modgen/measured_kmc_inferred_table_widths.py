"""Generators for measured_kmc_inferred_table_widths (tests/module_diff.py): `*(table + (i * 4))` reads of an `extern char table[]`
and diff rows where the target loads a halfword/word of the table at the place the candidate loads a byte."""
from . import common

NAME = "func_80001234"
TABLES = ["D_80001000", "tbl", "words"]


def load(op, sym, rng):
    return f"{op} ${rng.choice(['v0', 'a0', 't1'])}, %lo({sym})(${rng.choice(['v1', 'a1'])})"


def variants(rng):
    tables = rng.sample(TABLES, 2)
    lines = []
    for _ in range(rng.randint(1, 6)):
        t = rng.choice(tables)
        idx, stride = rng.choice(["i", "idx", "n"]), rng.choice(["2", "4", "0x8", "12u"])
        ctx = rng.choice(["    x = {};\n", "    foo({});\n", "    {} = 1;\n", "    {} += 2;\n", "    y = &{};\n", "    ++{};\n", "    y = z & {};\n",
                          "    x = {} == 3;\n", "    {}++;\n", "    x = 1 + {};\n", "    z = {} - 1;\n", "    {} = {} + 1;\n"])
        access = f"*({t} + ({idx} * {stride}))"
        lines.append(ctx.replace("{}", access))
    body = "".join(lines)
    if rng.random() < .05:
        body += "    volatile int q;\n"
    head = rng.choice(["void %s(s32 i) {", "s32 %s(s32 i, s32 idx) {"]) % NAME
    src = head + "\n" + body + "}\n"
    header = "".join(rng.choice([f"extern char {t}[];\n", f"extern char {t} [ ] ;\n", f"extern int {t}[];\n", f"extern volatile char {t}[];\n", "", f"extern char {t}[];\n"])
                     for t in tables)
    rows = []
    for _ in range(rng.randint(0, 6)):
        t = rng.choice(tables)
        a = rng.choice(["lhu", "lw", "lw", "lhu", "lh", "lb"])
        b = rng.choice(["lb", "lbu", "lbu", "lh"])
        sym2 = t if rng.random() < .9 else rng.choice(tables)
        if rng.random() < .1:
            rows.append([" ", load(a, t, rng), load(b, sym2, rng)])
        elif rng.random() < .1:
            rows.append(["i", "nop", load(b, sym2, rng)])
        else:
            rows.append([rng.choice(["i", "r", "i"]), load(a, t, rng), load(b, sym2, rng)])
    for t in tables:
        if rng.random() < .7:
            rows.append(["i", load(rng.choice(["lhu", "lw"]), t, rng), load(rng.choice(["lb", "lbu"]), t, rng)])
    return [src, NAME if rng.random() < .96 else "other", header, rows]


FUNCTIONS = {"measured_kmc_inferred_table_widths.variants": variants}
