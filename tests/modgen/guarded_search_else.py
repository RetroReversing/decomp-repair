"""Generators for guarded_search_else (tests/module_diff.py): m2c's rotated table search with the body in the `else` arm."""
from .common import mutate

ASMS = ["", "", "glabel f\n/* 0 */ jal helper\n/* 4 */ addiu $a0, $zero, 1\n/* 8 */ jr $ra\n", "glabel f\n/* 0 */ lw $a0, 0($sp)\n/* 4 */ jal g\n/* 8 */ nop\n/* c */ jr $ra\n"]


def args(rng):
    ind = rng.choice(["    ", "    ", "  ", "\t"])
    arr = rng.choice(["table", "sTable", "arg0->ids", "D_800A1000"])
    key = rng.choice(["arg1", "0x12", "7", "-1"])
    end = rng.choice(["0xFF", "0", "END"])
    mask = rng.choice(["0xFFFF"] * 6 + ["0xFF", "0xFfff", "0xFFF", "0xFFFFF"])
    copy = rng.choice(["var_v0", "v"])
    index = rng.choice(["i", "var_a1"])
    loop = rng.choice(["loop_11", "loop_4"])
    found = rng.choice(["block_13", "block_9"])
    mid = rng.choice([f"{arr}[{index} & {mask}]", f"{arr}[{copy}]", f"{arr}[{index} & {mask}]", f"{arr}[i]"])
    decl = rng.choice([f"s32 {index};", f"u32 {index};", f"u16 {index};", f"int {index};", ""])
    cdecl = rng.choice([f"s32 {copy};", f"u32 {copy};", ""])
    start = f"{index} = 0;" if rng.random() < .9 else f"{index} = 1;"
    body = rng.choice(["body_a(1);", f"x = {copy};", f"call({index}, {arr});", f"y = ({index} & {mask}) + 1;", f"z = {index} & {mask};"])
    rt = rng.choice(["void"] * 6 + ["s32"])
    trailing = rng.choice(["", "", "\n", "    ", "}\n"])
    src = (f"{rt} f(s32 arg1)\n{{\n{ind}{decl}\n{ind}{cdecl}\n\n{ind}{start}\n"
           f"{ind}if ({arr}[0] != {key}) {{\n{ind}    {copy} = 0 & {mask};\n{loop}:\n"
           f"{ind}    if ({arr}[{copy}] != {end}) {{\n{ind}        {index} += 1;\n{ind}        {copy} = {index} & {mask};\n"
           f"{ind}        if ({mid} == {key}) {{\n{ind}            goto {found};\n{ind}        }}\n{ind}        goto {loop};\n"
           f"{ind}    }}\n{ind}}} else {{\n{found}:\n{ind}    {body}\n{ind}}}\n}}\n{trailing}")
    src = mutate(rng, src, [(" = 0;", " = 0 ;"), ("goto " + found, "goto  " + found), (f"{found}:\n", f"{found}: \n"), ("{\n", "{ /* c */\n"),
                            (f"{loop}", f"{loop}2")], (0, 0, 0, 0, 1))
    return [src, rng.choice(["f"] * 14 + ["g"]), rng.choice(ASMS)]


FUNCTIONS = {"guarded_search_else.variants": args}
