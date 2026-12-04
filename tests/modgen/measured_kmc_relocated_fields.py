"""Generators for measured_kmc_relocated_fields (tests/module_diff.py): the four draft shapes of tests/test_measured_kmc_relocated_fields.py
with random names, offsets, row markers and symbol tables, plus mutations on each guard. `resolve` is a dict symbol -> address."""
from decomprepair.measured_kmc_relocated_fields import variants as _variants

from .common import mutate

PTR = '''{ext}
void {fn}(void *{arg}) {{
    M2C_FIELD(M2C_FIELD(&{base}, void **, {off}), s8 *, 0x2E) = 1;
    M2C_FIELD(M2C_FIELD(&{base}, void **, {off}), s8 *, 0x2F) = (s8) ((s32) M2C_FIELD({arg}, s32 *, 0x90) / 2);
}}'''
BYTE = '''void {fn}(void *{arg}) {{
    s32 v;
    if ((u8) M2C_FIELD(&{base}, u8 *, {off}) >= 2U) {{
        v = M2C_FIELD({arg}, s32 *, 0xC);
        if (!(v & 6)) {{ M2C_FIELD({arg}, s32 *, 0xC) = (s32) (v | 2); }}
    }} else {{ M2C_FIELD(&{base}, u8 *, {off}) = (u8) (M2C_FIELD(&{base}, u8 *, {off}) + 1); }}
}}'''
SWAP = '''void {fn}(void) {{
    s32 v;
    M2C_FIELD(&{base}, s32 *, {off}) = (s32) M2C_FIELD(&{base}, s32 *, {off2});
    v = M2C_FIELD(&{base}, s32 *, {off});
    M2C_FIELD(&{base}, s32 *, {off2}) = v;
}}'''
ADDR = '''s32 {fn}(s32 {arg}) {{
    return M2C_FIELD(&{base}, s32 *, {off}) + ((M2C_FIELD((M2C_FIELD(&{base}, s32 *, {off}) + ({arg} & 0xFFFF)), u8 *, 0x32) * 0x28) + 0x44);
}}'''


def args(rng):
    kind = rng.choice(["ptr", "byte", "swap", "addr"])
    fn, arg, base = rng.choice(["f", "f", "g"]), rng.choice(["arg", "arg", "a"]), rng.choice(["base", "base", "b"])
    off = rng.choice(["0x20", "0x20", "32", "0x10"])
    off2 = rng.choice(["0x20", "0x10", "0x14"])
    a, b = "global_a", "global_b"
    resolve = {base: 0x1000, a: 0x1020, b: 0x1010}
    nops = ['nop'] * rng.randint(5, 9)
    if kind == "ptr":
        source = PTR.format(ext=rng.choice(["extern int base;", ""]), fn=fn, arg=arg, base=base, off=off)
        lines = [f'lui $v1, %hi({a})', 'sb $v0, 47($a0)'] + nops
        changes = [('<', f'lui $a0, %hi({a})', '')]
    elif kind == "byte":
        source = BYTE.format(fn=fn, arg=arg, base=base, off=off)
        lines = [f'lui $v1, %hi({a})', 'sltiu $v0, $v1, 2'] + nops
        changes = [('<', f'lui $at, %hi({a})', '')]
    elif kind == "swap":
        source = SWAP.format(fn=fn, base=base, off=off, off2=off2)
        lines = [f'lui $v1, %hi({b})', f'sw $v1, %lo({a})($at)'] + nops
        changes = [('<', f'lui $v0, %hi({a})', '')]
    else:
        source = ADDR.format(fn=fn, arg=arg, base=base, off=off)
        lines = [f'lui $a1, %hi({a})', 'addiu $v0, $v0, 68'] + nops
        changes = [('>', '', 'addiu $v1, $v1, 68')]
    rows = [(' ', l, l) for l in lines] + changes
    if kind == "swap" and rng.random() < .8:
        rows = [rows[-1]] + rows[:-1]
    source = mutate(rng, source, rounds=(0,) * 5 + (1, 2), edits=[
        ("0x2E", "0x2D"), ("0x90", "0x94"), ("volatile ", ""), ("void ", "volatile void "), ("2U", "3U"), ("0x28", "0x2C"), ("0x20", "0x21"), ("0xC", "0xD"),
        (" = v;", " = v + 1;"), ("(void)", "(int)"), ("s32 f", "int f"),
    ])
    k = rng.random()
    if k < .1:
        resolve[rng.choice(list(resolve))] += 4
    elif k < .14:
        resolve.pop(rng.choice(list(resolve)))
    elif k < .17:
        resolve = None
    k = rng.random()
    if k < .06:
        rows = rows[:rng.randint(0, 9)]
    elif k < .1:
        rows = [r for r in rows if r[0] == ' '] + [(' ', 'nop', 'nop')] * 3
    elif k < .13:
        rows[0] = ('r', rows[0][1], rows[0][2])
    header = rng.choice([""] * 6 + [f"extern void *{a};", f"void {fn}(void);", "#define x 1", "int __repair_table_base;"])
    return [source, fn if rng.random() < .97 else "nope", header, rows, resolve]


def _run(source, name, header, rows, resolve):
    return _variants(source, name, header, rows, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_kmc_relocated_fields.variants": args}
WRAPPERS = {"measured_kmc_relocated_fields.variants": _run}
