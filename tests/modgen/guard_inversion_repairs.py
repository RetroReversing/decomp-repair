"""Generators for guard_inversion_repairs (tests/module_diff.py): m2c guard-and-tail functions, byte-toggle drafts and their
assembly, and the measured rows of a null-return guard."""
from .common import mutate


def _guard_source(rng):
    cond = rng.choice(["D_8010086A", "arg0 == 0", "p == NULL", "!(a <= b)", "a < b", "x == 1 && y", "f(a) != 2", "(a & 3) == 0", ""])
    ind = rng.choice(["    ", "    ", "  ", "\t"])
    value = rng.choice(["var_v0", "0", "1", "arg1", ""])
    work = [f"{ind}D_800E09B8 = arg1;", f"{ind}call(arg0);", f"{ind}var_v0 = 1;", f"{ind}if (q) {{", f"{ind}    z = 2;", f"{ind}}}", f"{ind}loop_3:", f"{ind}x += 1;"]
    rng.shuffle(work)
    work = work[:rng.randint(0, 4)]
    if rng.random() < .15:
        work.append("")
    arm_style = rng.choice(["inline", "braces", "braces", "bare"])
    if arm_style == "inline":
        guard = f"{ind}if ({cond}) return {value};"
    elif arm_style == "braces":
        guard = f"{ind}if ({cond}) {{\n{ind}    return {value};\n{ind}}}"
    else:
        guard = f"{ind}if ({cond})\n{ind}    return {value};"
    first = f"{ind}var_v0 = 0;"
    tail = f"{ind}return {rng.choice(['var_v0', '1', '0'])};"
    lines = [first, guard] + work + [tail]
    if rng.random() < .3:
        lines.insert(2, f"{ind}if (a2) {{\n{ind}    return 3;\n{ind}}}")
    body = "\n".join(lines)
    src = f"s32 f(s32 arg0, s32 arg1) {{\n{body}\n}}\n"
    if rng.random() < .2:
        src += "\ns32 g(void) {\n    return 0;\n}\n"
    return mutate(rng, src, [("return", "return  "), (";\n", "; /* c */\n"), ("{\n", "{ // x\n"), ("}\n", "}")], (0, 0, 0, 1))


def variants_args(rng):
    return [_guard_source(rng), rng.choice(["f"] * 14 + ["g", "h"])]


def _toggle(rng):
    off = rng.choice([12, 12, 0x10, 5, 0])
    bit = rng.choice([4, 4, 4, 1, 0x80, 3])
    clear = (bit ^ 255) if rng.random() < .93 else 0xF0
    offs = f"{off}" if off or rng.random() < .5 else ""
    sb_offs = offs if rng.random() < .93 else "13"
    clr = hex(clear)
    regs = rng.choice([("$v1", "$v0", "$a0"), ("$v1", "$v0", "$a0"), ("$v0", "$v0", "$a0"), ("$v1", "$v1", "$a0")])
    value, result, base = regs
    op = rng.choice(["beql"] * 15 + ["bnel"])
    asm = (f"lbu {value}, {offs}({base})\nandi {result}, {value}, {bit}\n{op} {result}, $zero, .Lmerge\nori {result}, {value}, {bit}\n"
           f"andi {result}, {value}, {clr}\n.Lmerge:\nsb {result}, {sb_offs}({base})\n")
    if rng.random() < .2:
        asm = asm + asm.replace(".Lmerge", ".Lm2")
    if rng.random() < .3:
        asm = "glabel toggle\n" + "\n".join("/* 0 0 00000000 */ " + l if rng.random() < .3 else l for l in asm.splitlines()) + "\nendlabel toggle\n"
    bit_s = rng.choice([str(bit), hex(bit)])
    mask = rng.choice([hex(clear).upper().replace("0X", "0x"), hex(clear), str(clear)]) if rng.random() < .95 else "0xFB"
    field = f"M2C_FIELD(p, u8 *, {off})"
    decl = "    u8 old;\n    u8 next;\n" if rng.random() < .93 else "    u8 old;\n"
    src = (f"void toggle(void *p) {{\n{decl}    old = {field};\n    if (!(old & {bit_s})) {{\n        next = old | {bit_s};\n    }} else {{\n"
           f"        next = old & {mask};\n    }}\n    {field} = next;\n}}\n")
    src = mutate(rng, src, [("old | ", "old | 2 | "), ("p, u8", "p, s8"), ("next = old &", "next = 0; next = old &"), ("toggle", "toggle2")], (0, 0, 0, 0, 1))
    return [src, rng.choice(["toggle"] * 14 + ["other"]), asm]


def toggle_rewrite(rng):
    return _toggle(rng)


def toggle_applies(rng):
    return [_toggle(rng)[2]]


def rows_args(rng):
    src = _guard_source(rng)
    target = rng.choice([["bnez $v0, 0x24", "nop", "j f+0x30", "move $v0, $zero"], ["bnez $v0, 0x24", "nop", "j f+0x30", "addu $v0, $zero, $zero"],
                         ["bnez $v1, 0x24", "nop", "j f+0x30", "move $v0, $zero"], ["bnez $v0, 8", "nop", "j x", "nop"]])
    candidate = rng.choice([["beql $v0, $zero, 0x28", "move $v0, $zero"], ["beql $v0, $zero, 0x28", "addu $v0, $zero, $zero"],
                            ["bne $v0, $zero, 4", "move $v0, $zero"]])
    rows = [["o", a, ""] for a in target] + [["o", "", b] for b in candidate]
    if rng.random() < .3:
        rows = [["o", a, a] for a in target]
    if rng.random() < .1:
        rows = rows[:-1]
    return [src, "f", rows]


FUNCTIONS = {"guard_inversion_repairs.variants": variants_args, "guard_inversion_repairs.rewrite_byte_toggle": toggle_rewrite,
             "guard_inversion_repairs.byte_toggle_applies": toggle_applies, "guard_inversion_repairs.measured_null_return_variants": rows_args}
