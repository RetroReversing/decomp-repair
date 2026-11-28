"""Generators for measured_kmc_indirect_byte_table: a `*(s32 *)*(table + (index * stride))` read and the target/candidate rows that prove a byte load."""
NAMES = ["f", "func_80001234"]


def source(rng, name):
    table = rng.choice(["records", "records", "tab"])
    expr = rng.choice([f"*(s32 *)*({table} + (index * 100))", f"*(s32 *)*({table} + (index * 0x64))", f"*(s32 *)*({table} + (index++ * 100))", f"*(s32*)*({table}+(index*8))"])
    second = rng.choice(["", "", "", f"\n    x = {expr};"])
    assign = rng.choice(["index = arg & 0xFFFF;", "index = arg & 65535;", "index = arg & 0xff;", "index = arg & 0xFFFF; index = arg & 0xFFFF;"])
    pre = rng.choice([f"extern char {table}[];\n", f"extern char {table}[];\n", f"extern int {table}[];\n", ""])
    return f"{pre}void {name}(int arg) {{\n    int index;\n    {assign}\n    if ({expr} == 0) call(index);{second}\n}}\n"


def rows(rng):
    sym = rng.choice(["records", "tab", "records"])
    out = [("o", "sw $ra, 0x10($sp)", "") if rng.random() < .7 else ("o", "sw $ra, 0x10($sp)", "sw $ra, 8($sp)")]
    out.append(("o", "", rng.choice(["sw $ra, 0x10($sp)", "sw $ra, 16($sp)", "sw $s0, 16($sp)"])))
    if rng.random() < .9:
        out.append(("o", "", f"lb $v0, %lo({sym})($at)"))
    out.append(("i", f"lw $v0, %lo({sym})($at)", "lw $v0, ($v0)") if rng.random() < .9 else (" ", f"lw $v1, %lo({sym})($at)", ""))
    if rng.random() < .9:
        out.append(("<", rng.choice(["lbu $v0, ($v0)", "lbu $v0, 0($v0)", "lbu $v0, 0x0($v0)", "lbu $v1, ($v0)"]), ""))
    rng.shuffle(out) if rng.random() < .1 else None
    return out


def args(rng):
    name = rng.choice(NAMES)
    header = rng.choice(["", "extern char records[];", "extern char tab[];"])
    return [source(rng, name if rng.random() < .95 else "other"), name, header, rows(rng)]


FUNCTIONS = {"measured_kmc_indirect_byte_table.variants": args}
