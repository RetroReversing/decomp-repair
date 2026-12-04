"""Generators for measured_kmc_branch_pointer (tests/module_diff.py): the 23 target rows plus the two added rows and the source of
tests/test_measured_kmc_branch_pointer.py with random names and mutations on the rows, the source shape, and the declarations."""
from .common import mutate

OPS = '''addiu $sp, $sp, -24
sw $s0, 16($sp)
sw $ra, 20($sp)
jal {disable}
move $s0, $a0
andi $s0, $s0, 255
beqz $s0, 52
move $a0, $v0
lui $v1, %hi({pointer})
lw $v1, %lo({pointer})($v1)
lhu $v0, ($v1)
j {fn}+68
ori $v0, $v0, 32
lui $v1, %hi({pointer})
lw $v1, %lo({pointer})($v1)
lhu $v0, ($v1)
andi $v0, $v0, 65503
jal {restore}
sh $v0, ($v1)
lw $ra, 20($sp)
lw $s0, 16($sp)
jr $ra
addiu $sp, $sp, 24'''

SOURCE = '''{ext}
void {fn}(s32 {input}) {{
    s32 {state};
    u16 {value};
    {state} = {disable}();
    if ({input} & 0xFF) {{
        {value} = *{pointer} | 0x20;
    }} else {{
        {value} = *{pointer} & 0xFFDF;
    }}
    *{pointer} = {value};
    {restore}({state});
}}
'''


def args(rng):
    fn = rng.choice(["f", "f", "g"])
    pointer = rng.choice(["pointer", "ptr"])
    disable, restore = rng.choice([("disable", "restore"), ("off", "on")])
    state, value, inp = rng.choice([("state", "value", "input"), ("s", "v", "i"), ("s", "s", "i")])
    ops = OPS.format(fn=fn, pointer=pointer, disable=disable, restore=restore).splitlines()
    rows = [(' ', op, op) for op in ops]
    rows += [('>', '', f'lui $v0, %hi({pointer})'), ('>', '', f'lw $v0, %lo({pointer})($v0)')]
    source = SOURCE.format(ext=rng.choice([f"extern u16 *{pointer};"] * 6 + [f"extern u16 {pointer};", ""]), fn=fn, input=inp, state=state, value=value,
                           pointer=pointer, disable=disable, restore=restore)
    source = mutate(rng, source, rounds=(0,) * 6 + (1, 2), edits=[
        ("0x20", "0x40"), ("0xFFDF", "0xFFFF"), ("&", "|"), ("void ", "int "), ("(s32 ", "(u32 "), ("} else {", "} else if (x) {"), ("u16 ", "u32 ")])
    k = rng.random()
    if k < .08:
        rows = rows[:-1]
    elif k < .12:
        rows[-1] = ('>', '', 'nop')
    elif k < .16:
        rows[rng.randrange(len(rows))] = ('r', 'nop', 'nop')
    elif k < .2:
        rows = [(t, l.replace("$v1, 16", "$v1, 20"), r) for t, l, r in rows]
    elif k < .24:
        rows[-2] = ('>', '', f'lui  $v0,  %hi({pointer})')
    header = rng.choice([""] * 8 + ["#define __repair_branch_pointer x", f"#define {pointer} q"])
    return [source, fn if rng.random() < .97 else "nope", header, rows]


FUNCTIONS = {"measured_kmc_branch_pointer.variants": args}
