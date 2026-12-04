"""Generators for measured_kmc_halfword_count_loop (tests/module_diff.py): the source and 27 target rows of tests/test_measured_kmc_halfword_count_loop.py
with random symbol names and mutations that break each piece of evidence (ordering, stride, names, declarations, macros) one at a time."""
from .common import mutate

SOURCE = '''
extern M2C_UNK {table};
extern M2C_UNK {data};
extern {startty} {start};
void {fn}(s32 {arg}) {{
    s32 {tmp};
    s32 {idx};
    {idx} = 0;
    if (*(&{table} + (({arg} & 0xFFFF) * 2)) != 0) {{
        do {{
            {call}((({start} + {tmp}) * {stride}) + &{data}, {tmp});
            {tmp} = {idx} & 0xFFFF;
            {idx} += 1;
        }} while ((u32) ({idx} & 0xFFFF) < (u16) *((({arg} & 0xFFFF) * 2) + &{table}));
    }}
}}'''


def target(t, d, s, c):
    return [
        'andi $v0, $a0, 0xffff', 'sll $v0, $v0, 1', f'lui $at, %hi({t})', 'addu $at, $at, $v0', f'lhu $v0, %lo({t})($at)', 'beqz $v0, 0x90',
        f'lui $s2, %hi({d})', f'addiu $s2, $s2, %lo({d})', 'andi $v0, $a0, 0xffff', f'lui $v1, %hi({t})', f'addiu $v1, $v1, %lo({t})',
        'sll $v0, $v0, 1', 'addu $s1, $v0, $v1', f'lui $v0, %hi({s})', f'lhu $v0, %lo({s})($v0)', 'andi $a1, $s0, 0xffff', 'addu $v0, $v0, $a1',
        'sll $a0, $v0, 1', 'addu $a0, $a0, $v0', 'sll $a0, $a0, 3', 'addu $a0, $a0, $v0', 'sll $a0, $a0, 2', f'jal {c}', 'addu $a0, $a0, $s2',
        'lhu $v1, ($s1)', 'sltu $v0, $v0, $v1', 'bnez $v0, 0x4c']


def args(rng):
    t, d, s, c = rng.choice([("counts", "records", "start", "consume"), ("t", "d", "s", "c"), ("counts", "counts", "start", "consume")])
    arg, tmp, idx = rng.choice([("arg", "temp", "i"), ("a", "b", "c"), ("arg", "arg", "i")])
    stride = rng.choice(["0x64", "100", "0x64", "0x68", "100u"])
    fn = rng.choice(["f", "f", "g"])
    source = SOURCE.format(table=t, data=d, start=s, call=c, arg=arg, tmp=tmp, idx=idx, stride=stride, fn=fn, startty=rng.choice(["u16"] * 9 + ["u32"]))
    source = mutate(rng, source, rounds=(0,) * 6 + (1, 2), edits=[
        (f"s32 {tmp};", f"s32 {tmp} = 0;"), ("extern M2C_UNK", "extern s32"), ("0xFFFF", "0xFFF"), ("u16)", "u32)"), (" += 1", " += 2"),
        ("void ", "int "), ("do {", "/* x */ do {"), ("!= 0)", "!= 1)"), ("2)", "4)"),
    ])
    lines = target(t, d, s, c)
    if rng.random() < .3:
        lines = [l.replace("0xffff", "65535") for l in lines]
    k = rng.random()
    if k < .06:
        lines = lines[:-rng.randint(1, 4)]
    elif k < .12:
        lines = [l.replace(f"%hi({t})", "%hi(other)", 1) if l.startswith("lui $v1") else l for l in lines]
    elif k < .16:
        lines[rng.randrange(len(lines))] = "nop"
    elif k < .2:
        lines = []
    elif k < .24:
        lines[6:8], lines[0:2] = lines[0:2], lines[6:8]
    elif k < .27:
        lines[24] = "lhu $v1, 0($s1)"
    rows = [('r', l, '') for l in lines]
    header = rng.choice([""] * 8 + [f"#define {c}(x,y) other(x,y)", f"#define {arg} q"])
    return [source, fn if rng.random() < .97 else "nope", header, rows]


FUNCTIONS = {"measured_kmc_halfword_count_loop.variants": args}
