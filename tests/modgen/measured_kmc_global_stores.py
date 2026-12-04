"""Generators for measured_kmc_global_stores (tests/module_diff.py): the two shapes of tests/test_measured_kmc_global_stores.py
(two stores through a reloaded pointer; a word address written back into its base local) with random names, offsets, mutations on every
guard, row lists and symbol tables. `resolve` is a dict symbol -> address (WRAPPERS passes its `.get`)."""
from decomprepair.measured_kmc_global_stores import variants as _variants

from .common import mutate

SOURCE = '''s32 {fn}(void) {{
    M2C_FIELD(M2C_FIELD(&{owner}, void **, {po}), s32 *, 4) = (s32) M2C_FIELD(&{data}, s32 *, {fo});
    M2C_FIELD(M2C_FIELD(&{owner}, void **, {po}), s32 *, 0) = (s32) M2C_FIELD(&{data}, s32 *, {so});
    return 1;
}}'''
TARGET = '''lui $v1, %hi({ptr})
lw $v1, %lo({ptr})($v1)
lui $v0, %hi({first})
lw $v0, %lo({first})($v0)
sw $v0, 4($v1)
lui $v1, %hi({ptr})
lw $v1, %lo({ptr})($v1)
lui $v0, %hi({second})
lw $v0, %lo({second})($v0)
sw $v0, ($v1)
jr $ra
addiu $v0, $zero, 1'''
WB = '''extern s32 {slot};
void {fn}(void) {{
    u32 {base};
    {base} = *((u32 *) ptr);
    {slot} = {base} + (((used + 1) << 1) << 5);
    {base} = *((u32 *) other);
    use({base});
}}'''


def args_stores(rng):
    fn = rng.choice(["f", "g"])
    ptr, first, second = rng.choice([("ptr", "first", "second"), ("p", "a", "b"), ("p", "a", "a")])
    po, fo, so = rng.choice([(0x10, 0x20, 0x30), (16, 32, 48), (0x10, 0x20, 0x30)])
    lines = TARGET.format(ptr=ptr, first=first, second=second).splitlines()
    rows = [(' ', x, x) for x in lines]
    rows[7] = rng.choice([('<', lines[7], ''), ('<', lines[7], ''), ('<', lines[7], ''), (' ', lines[7], lines[7]), ('>', '', lines[7])])
    source = SOURCE.format(fn=fn, owner="owner", data="data", po=hex(po) if rng.random() < .7 else po, fo=hex(fo), so=hex(so))
    source = mutate(rng, source, rounds=(0,) * 4 + (1, 2), edits=[
        ("0x30", "0x34"), ("s32 f", "volatile s32 f"), ("return 1;", "volatile s32 v; return 1;"), ("return 1", "return 2"), ("(void)", "(int)"),
        ("void **", "s32 **"), ("&data", "&owner"), (", 4)", ", 8)"),
    ])
    resolve = {"owner": 0x1000, "data": 0x2000, ptr: 0x1000 + po, first: 0x2000 + fo, second: 0x2000 + so}
    k = rng.random()
    if k < .08:
        resolve[rng.choice(list(resolve))] += rng.choice([4, 1])
    elif k < .12:
        resolve.pop(rng.choice(list(resolve)))
    elif k < .16:
        resolve = None
    elif k < .19:
        resolve = {}
    k = rng.random()
    if k < .05:
        rows = rows[:rng.randint(0, 11)]
    elif k < .09:
        rows = [(' ', x, x) for x in lines]
    header = rng.choice([""] * 7 + [f"extern void *{ptr};", f"s32 {fn}(void);"])
    return [source, fn if rng.random() < .97 else "nope", header, rows, resolve]


def args_writeback(rng):
    fn = rng.choice(["f", "g"])
    slot, base = rng.choice([("slot", "base"), ("slot", "b"), ("s", "base")])
    source = WB.format(fn=fn, slot=slot, base=base)
    source = mutate(rng, source, rounds=(0,) * 3 + (1, 2), edits=[
        (f"{base} = *((u32 *) other);", f"{base} = {base} + 1;"), (f"{base} = *((u32 *) other);", f"if (used) {base} = 0;"),
        ("u32 ", "s32 "), ("extern s32", "extern u8"), ("<< 5", "<< 6"), ("(((used + 1)", "(((used + 2)"), (f"use({base})", f"use(&{base})"),
        ("ptr", "other"), (f"{slot} =", f"{slot} = 1; {slot} ="), (f"{slot} =", f"/*c*/ {slot} ="), ("extern", "#define slot 1\nextern"),
    ])
    sym = rng.choice(["target_slot", "target_slot", slot])
    add = rng.choice([('$v1', '$v0'), ('$v1', '$v0'), ('$v1', '$v1'), ('$a0', '$a1')])
    b, st = add
    rows = [
        ('|', f'addu {b}, {b}, {st}', f'addu {st}, {b}, {st}'),
        (' ', f'lui $at, %hi({sym})', f'lui $at, %hi({sym})'),
        ('|', f'sw {b}, %lo({sym})($at)', f'sw {st}, %lo({sym})($at)'),
    ]
    if rng.random() < .1:
        rows[1] = (' ', rows[1][1], 'nop')
    if rng.random() < .1:
        rows = rows[:-1]
    if rng.random() < .1:
        rows = rows + rows
    if rng.random() < .3:
        rows.insert(0, (' ', 'nop', 'nop'))
    resolve = {slot: 0x1000, "target_slot": 0x1000}
    k = rng.random()
    if k < .1:
        resolve["target_slot"] = 0x1004
    elif k < .2:
        resolve = None
    return [source, fn if rng.random() < .97 else "nope", rng.choice([""] * 5 + [f"extern s32 {slot};"]), rows, resolve]


def _run(source, name, header, rows, resolve):
    return _variants(source, name, header, rows, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_kmc_global_stores.variants": lambda rng: (args_stores if rng.random() < .55 else args_writeback)(rng)}
WRAPPERS = {"measured_kmc_global_stores.variants": _run}
