"""Generators for measured_kmc_relocated_pool (tests/module_diff.py): the source, 11 rows and symbol table of tests/test_measured_kmc_relocated_pool.py
with random names/offsets and mutations on each guard. `resolve` is a dict of symbol -> address (WRAPPERS passes its `.get`)."""
from decomprepair.measured_kmc_relocated_pool import variants as _variants

from .common import mutate

SOURCE = '''{ext}
{ret} {fn}(void) {{
    s32 *{cursor};
    {cursor} = (M2C_FIELD(&{base}, s32 *, {index}) * 4) + ((char *)&{base} + {table});
    *{cursor} += {amount};
}}'''


def args(rng):
    index, table = rng.choice([(0x18, 0x10), (24, 16), (8, 4), (0x18, 0x18)])
    amount = rng.choice([96, 0x60, 4, 1])
    amount_s = rng.choice([str(amount), hex(amount)])
    ix, tb = rng.choice([("index", "table"), ("idx", "tbl"), ("same", "same")])
    base = rng.choice(["state", "state", "s"])
    fn = rng.choice(["f", "f", "g"])
    target = f'''lui $v1, %hi({ix})
lw $v1, %lo({ix})($v1)
lui $v0, %hi({tb})
addiu $v0, $v0, %lo({tb})
sll $v1, $v1, 2
addu $v1, $v1, $v0
lw $v0, ($v1)
addiu $a0, $v0, {amount}
jr $ra
sw $a0, ($v1)'''.splitlines()
    rows = [(' ', l, l) for l in target]
    rows[0] = ('r', target[0], 'lui $v0, %hi(' + ix + ')')
    rows.insert(1, ('>', '', f'addiu $v0, $v0, %lo({ix})'))
    source = SOURCE.format(ext=rng.choice([f"extern M2C_UNK {base};"] * 3 + [""]), ret=rng.choice(["void"] * 8 + ["s32"]), fn=fn, cursor="cursor",
                           base=base, index=index if rng.random() < .5 else hex(index), table=table if rng.random() < .5 else hex(table), amount=amount_s)
    source = mutate(rng, source, rounds=(0,) * 6 + (1, 2), edits=[
        ("s32 *cursor", "volatile s32 *cursor"), ("0x18", "0x1C"), ("+= ", "-= "), ("(void)", "(int)"), ("* 4", "* 8"), (" = (M2C", " = 0; cursor = (M2C"),
    ])
    resolve = {base: 0x1000, ix: 0x1000 + index, tb: 0x1000 + table}
    k = rng.random()
    if k < .08:
        resolve[rng.choice(list(resolve))] += 4
    elif k < .12:
        resolve.pop(rng.choice(list(resolve)))
    elif k < .15:
        resolve = None
    k = rng.random()
    if k < .06:
        rows = rows[:rng.randint(0, 9)]
    elif k < .1:
        rows[0] = (' ', rows[0][1], rows[0][2])
    elif k < .14:
        rows.append((' ', 'nop', 'nop'))
        rows.append((' ', 'nop', 'nop'))
    elif k < .17:
        rows[3] = ('r', rows[3][1], rows[3][2])
    header = rng.choice([""] * 6 + [f"extern s32 {ix};", f"void {fn}(void);", f"int {fn};", "#define x 1"])
    return [source, fn if rng.random() < .97 else "nope", header, rows, resolve]


def _run(source, name, header, rows, resolve):
    return _variants(source, name, header, rows, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_kmc_relocated_pool.variants": args}
WRAPPERS = {"measured_kmc_relocated_pool.variants": _run}
