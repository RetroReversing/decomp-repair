"""Generators for measured_byte_signature (tests/module_diff.py): the source, rows and symbol table of tests/test_measured_byte_signature.py with random
names/offsets/constants and mutations on each guard. `resolve` is a dict of symbol -> address (WRAPPERS passes its `.get`)."""
from decomprepair.measured_byte_signature import variants as _variants

from .common import mutate

SOURCE = '''s32 {fn}(void) {{
    s32 {result};
    {result} = 0;
    if ((M2C_FIELD(&{base}, u8 *, {oa}) == {ca}) && (M2C_FIELD(&{base}, u8 *, {ob}) == {cb})) {{
        {result} = M2C_FIELD(&{base}, u8 *, {oc}) == {cc};
    }}
    return {result};
}}'''


def args(rng):
    oa = rng.choice([16, 4, 0x10])
    consts = [rng.choice([68, 0x44, 1, 255]), rng.choice([69, 0x45, 0]), rng.choice([29, 0x1D, 200])]
    def num(c):
        return rng.choice([str(c), hex(c)])
    lines = ['lui $a0, %hi(first)', 'lbu $a0, %lo(first)($a0)', f'addiu $v1, $zero, {consts[0]}', 'bne $a0, $v1, 56', 'move $v0, $zero',
             'lui $a0, %hi(second)', 'lbu $a0, %lo(second)($a0)', f'addiu $v1, $zero, {consts[1]}', 'bne $a0, $v1, 56', 'nop',
             'lui $v0, %hi(third)', 'lbu $v0, %lo(third)($v0)', f'xori $v0, $v0, {consts[2]}', 'sltiu $v0, $v0, 1', 'jr $ra', 'nop']
    rows = [('r', l, '') for l in lines]
    fn = rng.choice(["check", "check", "g"])
    names = rng.choice([dict(result="result", base="state"), dict(result="r", base="s"), dict(result="s", base="s")])
    source = SOURCE.format(fn=fn, oa=oa, ob=oa + 1, oc=oa + 2, ca=num(consts[0]), cb=num(consts[1]), cc=num(consts[2]), **names)
    source = mutate(rng, source, rounds=(0,) * 6 + (1, 2), edits=[
        ("0x44", "0x46"), ("result = 0;", "touch(); result = 0;"), ("s32 result", "volatile s32 result"), ("u8 *", "s8 *"), ("(void)", "(int)"),
        ("&&", "||"), ("s32 check", "void check"), ("}\n    return", "}\n    /* c */ return"),
    ])
    table = {names["base"]: 100, "first": 100 + oa, "second": 101 + oa, "third": 102 + oa}
    if rng.random() < .1:
        table[rng.choice(["first", "second", "third"])] += 1
    if rng.random() < .05:
        table.pop(names["base"])
    resolve = table if rng.random() < .93 else None
    header = rng.choice([""] * 8 + [f"#define {names['result']} shared", "int __repair_byte;"])
    if rng.random() < .08:
        rows = rows[:rng.randint(0, len(rows))]
    return [source, fn if rng.random() < .97 else "nope", header, rows, resolve]


def _run(source, name, header, rows, resolve):
    return _variants(source, name, header, rows, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_byte_signature.variants": args}
WRAPPERS = {"measured_byte_signature.variants": _run}
