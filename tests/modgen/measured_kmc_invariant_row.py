"""Generators for measured_kmc_invariant_row (tests/module_diff.py): the nested copy loop and the target/candidate instruction rows of
tests/test_measured_kmc_invariant_row.py with random local names and mutations on the loop shape, the rows, and the header."""
from .common import mutate

SOURCE = '''void {fn}(f32 *{src}, s32 {dst}) {{
    char *{rowptr};
    char *{srcptr};
    f32 {value};
    s32 {col};
    s32 {row};
    s32 {dstptr};
    {rowptr} = {src};
    {row} = 0;
    do {{
        {col} = 0;
        {srcptr} = {rowptr};
        {dstptr} = {dst};
{label}:
        {value} = *(f32 *){srcptr};
        {srcptr} += 4;
        {col} += 1;
        *(f32 *)(({row} * 4) + {dstptr}) = {value};
        {dstptr} += 0x10;
        if ({col} < 4) {{ goto {label}; }}
        {row} += 1;
        {rowptr} += 0x10;
    }} while ({row} < 4);
}}'''
TARGET = ['move $a3, $zero', 'sll $t1, $t0, 2', 'move $a2, $a0', 'move $v1, $a1', 'lwc1 $f0, ($a2)', 'addiu $a2, $a2, 4', 'addu $v0, $t1, $v1',
          'addiu $a3, $a3, 1', 'swc1 $f0, ($v0)']
CANDIDATE = ['move $a3, $zero', 'move $a2, $a0', 'move $v1, $a1', 'lwc1 $f0, ($a2)', 'addiu $a2, $a2, 4', 'addiu $a3, $a3, 1', 'sll $v0, $t0, 2',
             'addu $v0, $v0, $v1', 'swc1 $f0, ($v0)']


def args(rng):
    names = rng.choice([dict(src="src", dst="dst", rowptr="rowptr", srcptr="srcptr", value="value", col="col", row="row", dstptr="dstptr", label="loop"),
                        dict(src="a", dst="b", rowptr="c", srcptr="d", value="e", col="f", row="g", dstptr="h", label="l"),
                        dict(src="a", dst="b", rowptr="c", srcptr="d", value="e", col="f", row="g", dstptr="h", label="a")])
    fn = rng.choice(["f", "f", "g"])
    source = SOURCE.format(fn=fn, **names)
    source = mutate(rng, source, rounds=(0,) * 6 + (1, 2), edits=[
        (f"{names['col']} += 1;", f"{names['col']} += {names['row']};"), (f"{names['srcptr']} += 4;", f"{names['srcptr']} += 4; {names['row']} += 1;"),
        ("f32 *", "s32 *"), ("do {", "while (1) {"), (" < 4)", " < 5)"), ("0x10", "0x20"), ("void ", "int "), (f"(({names['row']} * 4)", f"(({names['row']} * 8)"),
        ("}\n", "/* x */}\n"),
    ])
    rows = [('r', a, b) for a, b in zip(TARGET, CANDIDATE)]
    k = rng.random()
    if k < .08:
        rows = rows[:-1]
    elif k < .12:
        rows = []
    elif k < .16:
        rows[rng.randrange(len(rows))] = ('r', 'nop', 'nop')
    elif k < .2:
        rows = [(t, a.replace("($a2)", "0($a2)"), b) for t, a, b in rows]
    header = rng.choice([""] * 8 + [f"#define {names['row']} get_row()", "#define repair_row_offset x", "int repair_row_offset_;"])
    return [source, fn if rng.random() < .97 else "nope", header, rows]


FUNCTIONS = {"measured_kmc_invariant_row.variants": args}
