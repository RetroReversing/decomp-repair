"""Generators for measured_kmc_byte_and_message (tests/module_diff.py): a function plus asm diff rows (tag, left, right)."""
from . import common

NAMES = ["func_80001000", "read", "f"]
SYMS = ["D_80002000", "bytes", "tab"]

REQUIRED = [("", "andi $v0, $v0, 65534"), ("", "sh $v0, 14($s0)"), ("lw $v1, 16($sp)", "lw $v0, 16($sp)"),
            ("andi $v0, $v0, 65534", ""), ("sh $v0, 14($s0)", "nop")]


def byte_rows(rng, sym, reg):
    rows = [(" ", f"lbu {reg}, %lo({sym})($a0)" if rng.random() < .9 else f"lw {reg}, %lo({sym})($a0)", f"lbu {reg}, %lo({sym})($a0)")]
    if rng.random() < .85:
        rows.append(("", "", f"sll {reg}, {reg}, 24"))
    if rng.random() < .85:
        rows.append(("", "", f"sra {reg}, {reg}, 24"))
    return rows


def message_source(rng, name, slot, offset, arg):
    clear = f"M2C_FIELD({arg}, u16 *, {offset}) = (u16) (M2C_FIELD({arg}, u16 *, {offset}) & 0xFFFE);"
    return (f"s32 {name}(void *arg0) {{\n    s32 *{slot};\n    func_1(arg0, &{slot}, 1);\n    {clear}\n"
            f"    if ({slot} == NULL) {{ goto {rng.choice(['end', 'L'])}; }}\n    return *{slot};\n}}\n")


def variants(rng):
    name = rng.choice(NAMES)
    sym = rng.choice(SYMS)
    reg = rng.choice(["$v0", "$t1", "$a2"])
    rows = []
    mode = rng.random()
    if mode < .45:
        body = f"s32 {name}(void) {{ return {sym}[0]; }}\n"
        if rng.random() < .1:
            body = f"s32 {name}(void) {{ return 1; }}\n"
        src = rng.choice([f"extern char {sym}[];\n", f"extern char {sym} [ ] ;\n", f"extern u8 {sym}[];\n", ""]) + body
        rows = byte_rows(rng, sym, reg)
        if rng.random() < .3:
            rows.append((rng.choice([" ", "-", "+"]), "addiu $v0, $v0, 0x10", "addiu $v0, $v0, 16"))
        header = rng.choice(["", "", f"extern char {sym}[];"])
    else:
        slot = rng.choice(["msg", "out"])
        offset = rng.choice(["14", "0xE", "0xe", "0x0E", "14u", "012", "0x10"] if rng.random() < .4 else ["14", "0xE"])
        arg = rng.choice(["arg0", "p"])
        src = message_source(rng, name, slot, offset, arg)
        if rng.random() < .1:
            src = src.replace("s32 *%s;" % slot, "volatile s32 *%s;" % slot, 1)
        if rng.random() < .1:
            src = src.replace("return *", "z = %s; return *" % slot, 1)
        if rng.random() < .1:
            src = src.replace(slot + " == NULL", slot + " != NULL", 1)
        header = ""
        rows = [(" ", f"nop{i}", f"nop{i}") for i in range(25 - len(REQUIRED) - 4)]
        for a, b in REQUIRED:
            rows.append(("-", a, b))
        rows += [("-", "xor $v0, $v1", "xor $v0, 0x1F"), ("+", "", ""), ("-", "j 0x10", "j 16"), (" ", "jr $ra", "jr $ra")]
        rows = rows[:25] if rng.random() < .85 else rows
        if rng.random() < .1:
            rows.pop(rng.randrange(len(rows)))
        # normalise: a row's tag ' ' means unchanged
    if rng.random() < .05:
        src = common.c_text(rng, 6)
    return [src, name, header, [list(r) for r in rows]]


FUNCTIONS = {"measured_kmc_byte_and_message.variants": variants}
