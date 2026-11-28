"""Generators for measured_kmc_halfword_flag_table (tests/module_diff.py): the byte-table flag store, varied."""
from . import common

NAMES = ["f", "func_80001000"]


def variants(rng):
    name = rng.choice(NAMES)
    table = rng.choice(["D_80001000", "flags", "tbl"])
    idx = rng.choice(["i", "idx", "arg1"])
    mask = rng.choice(["1", "0x8", "0x10U", "4"])
    other = table if rng.random() < .93 else "other"
    store = f"*({table} + {idx}) = *({other} + {idx}) | {mask};"
    if rng.random() < .1:
        store = f"*({table} + {idx}) = *({table} + {idx}) | {mask};\n  " + store
    vol = "volatile " if rng.random() < .08 else ""
    body = f"  {vol}int x;\n  {store}\n" if rng.random() < .95 else "  x = 1;\n"
    source = f"void {name}(int {idx})\n{{\n{body}}}\n"
    header = rng.choice([f"extern char {table}[];\n", f"extern char {table}[];\n", f"extern char {table}[];\n", f"extern char {table}[ ] ;\n", f"extern u8 {table}[];\n", ""])
    if rng.random() < .1:
        source = f"extern char {table}[];\n" + source
    rows = []
    for _ in range(rng.randint(0, 5)):
        kind = rng.choice(["lhu", "lbu", "sh", "sb", "nop"])
        sym = table if rng.random() < .9 else "other"
        a = {"lhu": f"lhu $v0, %lo({sym})($v1)", "lbu": f"lbu $v0, %lo({sym})($v1)", "sh": f"sh $v0, %lo({sym})($v1)",
             "sb": f"sb $a0, %lo({sym})($a1)", "nop": "nop"}[kind]
        rows.append([rng.choice([" ", "i", "r"]), a, a])
    # the paired changed rows the module looks for
    if rng.random() < .93:
        sym = table
        rows.append(["r", f"lhu $v0, %lo({sym})($v1)", f"lbu $v0, %lo({sym})($v1)"])
        if rng.random() < .93:
            rows.append(["r", f"sh $v0, %lo({sym})($v1)", f"sb $v0, %lo({sym})($v1)"])
    rng.shuffle(rows)
    return [source, name, header, rows]


FUNCTIONS = {"measured_kmc_halfword_flag_table.variants": variants}
