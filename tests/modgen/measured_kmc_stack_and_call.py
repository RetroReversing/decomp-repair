"""Generators for measured_kmc_stack_and_call (tests/module_diff.py): the stack-array and guarded-call samples of
tests/test_measured_kmc_stack_and_call.py with random names/offsets, mutated drafts, rows and symbol tables.
`resolve` is a dict symbol -> address (WRAPPERS passes its `.get`)."""
from decomprepair.measured_kmc_stack_and_call import variants as _variants

from .common import mutate

STACK_OPS = '''addiu $sp, $sp, -48
sw $s2, 40($sp)
move $s2, $a0
sw $s1, 36($sp)
move $s1, $zero
sw $s0, 32($sp)
addiu $s0, $zero, 16
sw $ra, 44($sp)
sw $zero, 16($sp)
sw $zero, 20($sp)
sw $zero, 24($sp)
lw $a1, {field}($s2)
addiu $s1, $s1, 1
move $a0, $s2
addiu $a2, $sp, 16
jal {call}
addu $a1, $a1, $s0
sltiu $v0, $s1, 12
bnez $v0, 44
addiu $s0, $s0, 20
lw $ra, 44($sp)
lw $s2, 40($sp)
lw $s1, 36($sp)
lw $s0, 32($sp)
jr $ra
addiu $sp, $sp, 48'''
STACK_SRC = '''
void {fn}(void *{arg}) {{
    s32 sp10; s32 sp14; s32 sp18; s32 off; u32 i;
    i = 0; off = 0x10; sp10 = 0; sp14 = 0; sp18 = 0;
    do {{ i += 1; {call}({arg}, M2C_FIELD({arg}, s32 *, {field}) + off, &sp10); off += 0x14; }}
    while (i < 0xCU);
}}
'''
CALL_OPS = '''lui $v0, %hi({guard})
lw $v0, %lo({guard})($v0)
addiu $sp, $sp, -32
move $v1, $a0
beqz $v0, 56
sw $ra, 24($sp)
lbu $v0, {fifth}($v1)
lui $a0, %hi({first})
lw $a0, %lo({first})($a0)
lbu $a1, {second}($v1)
lbu $a2, {third}($v1)
lbu $a3, {fourth}($v1)
jal {call}
sw $v0, 16($sp)
lw $ra, 24($sp)
jr $ra
addiu $sp, $sp, 32'''
CALL_SRC = '''
void {fn}(void *{arg}) {{
    if (M2C_FIELD(&{owner}, s32 *, {guardoff}) != 0) {{
        {call}(M2C_FIELD(&{other}, s32 *, {firstoff}),
              M2C_FIELD({arg}, u8 *, {second}), M2C_FIELD({arg}, u8 *, {third}), M2C_FIELD({arg}, u8 *, {fourth}), (s32) M2C_FIELD({arg}, u8 *, {fifth}));
    }}
}}
'''


def args(rng):
    fn, arg, call = rng.choice(["f", "g"]), rng.choice(["obj", "o"]), rng.choice(["draw", "paint"])
    if rng.random() < .5:
        field = rng.choice([128, 128, 64])
        ops = STACK_OPS.format(field=field, call=call).splitlines()
        rows = [(' ', op, op) for op in ops]
        rows[8] = rng.choice([('<', ops[8], ''), ('<', ops[8], ''), (' ', ops[8], ops[8])])
        source = STACK_SRC.format(fn=fn, arg=arg, call=call, field=rng.choice([str(field), hex(field), str(field)]))
        source = mutate(rng, source, rounds=(0,) * 4 + (1, 2), edits=[
            ("sp18 = 0", "sp18 = 1"), ("sp10; s32", "sp11; s32"), ("0xCU", "0xDU"), ("0x14", "0x18"), ("(void *", "(int *"), ("&sp10", "&sp14"), ("i = 0", "i = 1"),
        ])
        resolve = None if rng.random() < .5 else {}
    else:
        nums = [rng.choice([8, 9, 10, 12]) for _ in range(4)]
        second, third, fourth, fifth = nums
        ops = CALL_OPS.format(guard="guard", first="color", second=second, third=third, fourth=fourth, fifth=fifth, call=call).splitlines()
        rows = [(' ', op, op) for op in ops] + [(' ', '', '')] * 2
        rows[3] = rng.choice([('<', ops[3], ''), ('<', ops[3], ''), (' ', ops[3], ops[3])])
        goff, foff = rng.choice([(16, 24), (0x10, 0x18)])
        source = CALL_SRC.format(fn=fn, arg=arg, call=call, owner="state", other="state", guardoff=goff, firstoff=foff,
                                 second=second, third=third if rng.random() < .9 else 11, fourth=fourth, fifth=fifth)
        source = mutate(rng, source, rounds=(0,) * 4 + (1, 2), edits=[("!= 0", "!= 1"), ("(s32) ", ""), ("u8 *", "s8 *"), ("void *", "int *"), ("&state", "&other")])
        resolve = {"state": 100, "guard": 100 + goff, "color": 100 + foff}
        k = rng.random()
        if k < .1:
            resolve["color"] += 1
        elif k < .15:
            resolve.pop(rng.choice(list(resolve)))
        elif k < .2:
            resolve = None
    k = rng.random()
    if k < .05:
        rows = rows[:rng.randint(0, 18)]
    elif k < .08:
        rows = rows + [(' ', 'nop', 'nop')]
    header = rng.choice([""] * 7 + ["int __repair_words;", f"void {fn}(void);", "#define x"])
    if rng.random() < .05:
        header = "int __repair_call_base;"
    return [source, fn if rng.random() < .97 else "nope", header, rows, resolve]


def _run(source, name, header, rows, resolve):
    return _variants(source, name, header, rows, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_kmc_stack_and_call.variants": args}
WRAPPERS = {"measured_kmc_stack_and_call.variants": _run}
