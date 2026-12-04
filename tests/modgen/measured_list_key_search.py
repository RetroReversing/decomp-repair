"""Generators for measured_list_key_search (tests/module_diff.py): the source, rows and symbol table of tests/test_measured_list_key_search.py with random
names/offsets and mutations on each guard. `resolve` is a dict of symbol -> address (WRAPPERS passes its `.get`)."""
from decomprepair.measured_list_key_search import variants as _variants

from .common import mutate

SOURCE = '''void *{fn}(s32 {arg}) {{
    void *{result};
    void *{cursor};
    {cursor} = *M2C_FIELD(&{base}, void ***, {head});
    {result} = NULL;
    if ({cursor} != NULL) {{
    {label}:
        {result} = {cursor};
        if (M2C_FIELD({cursor}, s32 *, {key}) != {arg}) {{
            {cursor} = M2C_FIELD({cursor}, void **, {next});
            {result} = NULL;
            if ({cursor} != NULL) {{ goto {label}; }}
        }}
    }}
    return {result};
}}'''


def args(rng):
    head, key, nxt = rng.choice([(16, 12, 4), (0x10, 12, 4), (16, 0xc, 0x4), (8, 8, 0)])
    lines = ['lui $v0, %hi(head)', 'lw $v0, %lo(head)($v0)', 'lw $v1, ($v0)', 'beqz $v1, 44', 'move $v0, $zero', f'lw $v0, {key}($v1)',
             'beq $v0, $a0, 44', 'move $v0, $v1', f'lw $v1, {nxt}($v1)', 'bnez $v1, 20', 'move $v0, $zero', 'jr $ra', 'nop']
    rows = [(rng.choice(['r', ' ']), l, '') for l in lines]
    fn = rng.choice(["find", "find", "g"])
    names = rng.choice([dict(arg="key", result="result", cursor="cursor", base="state"), dict(arg="k", result="r", cursor="c", base="s"),
                        dict(arg="k", result="k", cursor="c", base="s")])
    source = SOURCE.format(fn=fn, head=head if rng.random() < .5 else hex(head), key=key, next=nxt, label="loop", **names)
    source = mutate(rng, source, rounds=(0,) * 6 + (1, 2), edits=[
        ("s32 *, 12", "s32 *, 16"), ("cursor = M2C_FIELD", "touch(); cursor = M2C_FIELD"), ("return result;", "/* retain */ return result;"),
        ("void *find", "s32 find"), ("(s32 key)", "(u32 key)"), ("!= key", "== key"), ("NULL;", "0;"), ("goto loop", "goto done"),
    ])
    base = 100
    table = {names["base"]: base, "head": base + head if rng.random() < .85 else base + head + 4}
    if rng.random() < .1:
        table.pop(names["base"])
    resolve = table if rng.random() < .93 else None
    header = rng.choice([""] * 8 + [f"#define {names['cursor']} aliased"])
    if rng.random() < .1:
        rows = rows[:rng.randint(0, len(rows))]
    elif rng.random() < .1:
        i = rng.randrange(len(rows))
        rows[i] = (rows[i][0], "nop", "")
    return [source, fn if rng.random() < .97 else "nope", header, rows, resolve]


def _run(source, name, header, rows, resolve):
    return _variants(source, name, header, rows, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_list_key_search.variants": args}
WRAPPERS = {"measured_list_key_search.variants": _run}
