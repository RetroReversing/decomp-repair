"""Generators for counter_derived_loop_offset (tests/module_diff.py): the offset loop with its asm tail, and the masked byte-table index."""
from . import common


def loop_case(rng):
    stride = rng.choice([40, 40, 40, 24, 12, 9, 5, 0x28, 96, 3, 6, 10, 7, 1])
    bound = rng.choice([32, 32, 16, 0x20, 100, 8])
    count, offset = rng.choice(["i", "cnt"]), rng.choice(["offset", "off"])
    if rng.random() < .03:
        offset = count
    setup = rng.choice([f"{count} = 0;\n    mode = 4;\n    {offset} = 0;"] * 3 + [f"{count} = 0;\n    {offset} = 0;", f"{count} = 0;\n    {offset} = 4;", f"{offset} = 0;\n    {count} = 0;"][:5])
    decls = rng.choice([f"s32 {count};\n    s32 {offset};"] * 6 + [f"u32 {count};\n    u32 {offset};", f"volatile s32 {count};\n    s32 {offset};", f"s32 {count};"])
    extra = rng.choice([""] * 20 + [f"call(&{offset}); ", f"{offset} += 1; ", "continue; ", f"{count} = 3; "])
    store = rng.choice(["*(s32 *)(table + OFF) = mode;"] * 14 + ["*(s32 *)(tbl + OFF) = mode;", "mode = OFF;", "*(s16 *)(table + OFF)=1;"]).replace("OFF", offset)
    hexb = rng.choice([f"{bound}", f"0x{bound:x}", f"0X{bound:X}"])
    hexs = rng.choice([f"{stride}", f"0x{stride:x}"])
    src = (f"void f(void) {{\n    {decls}\n    {setup}\n    do {{\n        {store}\n        {extra}{count} += 1;\n        {offset} += {hexs};\n    }} while ({count} < {hexb});\n}}\n")
    if rng.random() < .1:
        src = src.replace("do {", "do {\n        /* c */")
    asm_t = rng.choice(["sw"] * 9 + ["sh", "sb", "lw"])
    asm = (f"{asm_t} $a0, %lo({"tbl" if "tbl" in store else "table"})($at)\naddiu $a1, $a1, {rng.choice(['1', '1', '0x1'] * 4 + ['2'])}\n"
           f"{rng.choice(['slti'] * 3 + ['sltiu'] * 3 + ['sltu'])} $v0, $a1, {rng.choice([f'{bound}', f'0x{bound:x}'] * 5 + [f'0x{bound + 1:x}'])}\nbnez $v0, .Lloop\n"
           f"addiu $v1, $v1, {rng.choice([f'{stride}', f'0x{stride:x}'] * 5 + [f'0x{stride + 1:x}'])}\n")
    if rng.random() < .1:
        asm = asm.replace("addiu $a1, $a1", "addiu $a1, $a2").replace("$v0", "$V0")
    if rng.random() < .3:
        asm = "/* 1 */ " + asm.replace("\n", " /* x */\n")
    return src, asm


def variants(rng):
    src, asm = loop_case(rng)
    return [src, rng.choice(["f"] * 9 + ["g"]), rng.choice(["mips"] * 9 + ["arm", None]), rng.choice([asm] * 40 + [None])]


def masked_case(rng):
    mask = rng.choice([0xff, 0xffff, 0xff, 0x1ff])
    factor = rng.choice([2, 4, 8, 16, 3, 1, 65536])
    stride = 3 * factor
    index, table = rng.choice(["idx", "k"]), rng.choice(["gTable", "D_80100000"])
    decl = rng.choice([f"u32 {index};", f"s32 {index};", f"unsigned int {index};", f"int {index};", f"u8 {index};"])
    before = rng.choice(["", "x = 1;"[:0], " y = 2 ", f" a = {index} + "])
    mk = rng.choice([f"0x{mask:x}", f"{mask}", f"0X{mask:X}"])
    st = rng.choice([f"{stride}", f"0x{stride:x}"])
    pre_decl = decl if rng.random() < .95 else ""
    src = (f"u8 f(u32 arg0) {{\n    {pre_decl}\n    {index} = arg0 & {mk};{before}\n    return *((u8 *) &{table} + ({index} * {st}));\n}}\n")
    if rng.random() < .05:
        src = src.replace("return", f"p = &{index}; return")
    shift = factor.bit_length() - 1
    asm = (f"andi $v0, $a0, {rng.choice([f'0x{mask:x}', f'{mask}', '0xff'])}\nsll $v1, $v0, {rng.choice(['1', '0x1'])}\naddu $v1, $v1, $v0\n"
           f"sll $v1, $v1, {rng.choice([f'{shift}', f'0x{shift:x}', '2'])}\nlui $at, %hi({table})\naddu $at, $at, $v1\nlbu $v0, %lo({table})($at)\n")
    if rng.random() < .1:
        asm = asm.replace("addu $v1, $v1, $v0", "addu $v1, $v1, $a0")
    return src, asm


def masked(rng):
    src, asm = masked_case(rng)
    return [src, rng.choice(["f"] * 9 + ["g"]), rng.choice(["mips"] * 9 + ["arm", None]), rng.choice([asm] * 40 + [None])]


FUNCTIONS = {"counter_derived_loop_offset.variants": variants, "counter_derived_loop_offset.masked_byte_stride_variants": masked}
