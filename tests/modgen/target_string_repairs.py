"""Generators for target_string_repairs (tests/module_diff.py): string literals in calls, and assembly loading data symbols in their place.
`verified_variants` takes a `read_data` callable: the WRAPPERS stand-in answers from a `[symbol, text]` table (text plus a NUL, cut to the length)."""
from . import common

NAME = "func_80001000"
STRINGS = ["%s", "hello", "a b", "x\\n", "tab\\t", "", "ok"]
SYMS = ["D_800D2AA0", "D_800D2AB0", "D_800D2AC0", "str_1", "jtbl_80100000"]


def source(rng, lits):
    calls = "".join(f"    {rng.choice(['printf', 'puts', 'f'])}({lit}{rng.choice(['', ', x'])});\n" for lit in lits)
    if rng.random() < .1:
        calls += '    // "commented"\n'
    if rng.random() < .1:
        calls += '    c = "oops" + 1;\n'
    return "void %s(void) {\n%s}\n" % (NAME, calls)


def variants(rng):
    lits = [f'"{rng.choice(STRINGS)}"' for _ in range(rng.choice([1, 1, 2, 3, 5]))]
    syms = rng.sample(SYMS, rng.randint(1, 4))
    asm = "\n".join(rng.choice([f"lui $a0, %hi({s})\naddiu $a0, $a0, %lo({s})", f"lw $t0, %lo({s} )($at)"]) for s in syms)
    src = source(rng, lits)
    if rng.random() < .2:
        src = f"extern char {syms[0]}[];\n" + src
    if rng.random() < .1:
        src += common.c_text(rng, 3)
    return [src, NAME if rng.random() < .96 else "zz", asm if rng.random() < .95 else ""]


def verified(rng):
    texts = rng.sample(["%s", "hello", "a b", "ok", "x"], rng.randint(1, 3))
    counts = {t: rng.choice([1, 1, 2]) for t in texts}
    lits = [f'"{t}"' for t in texts for _ in range(counts[t])]
    rng.shuffle(lits)
    syms = dict(zip(texts, rng.sample(SYMS[:4], len(texts))))
    rows = []
    for t in texts:
        s = syms[t]
        for _ in range(counts[t] + (1 if rng.random() < .1 else 0) - (1 if rng.random() < .1 else 0)):
            hi = ["*", f"lui $a0, %hi({s})", "lui $a0, %hi(?local)"]
            lo = ["*", f"addiu $a0, $a0, %lo({s})", "addiu $a0, $a0, %lo(?local)"]
            if rng.random() < .08:
                lo[2] = "addiu $a1, $a0, %lo(?local)"
            seq = [hi, ["*", "nop", "nop"], lo] if rng.random() < .3 else [hi, lo]
            if rng.random() < .08:
                seq.insert(1, ["*", "jal func_x", "jal func_x"])
            rows.extend(seq)
    if rng.random() < .1:
        rows.append([" ", "lui $a0, %hi(D_1)", "lui $a0, %hi(?local)"])
    data = [[syms[t], t if rng.random() < .93 else "zzz"] for t in texts] if rng.random() < .95 else []
    src = source(rng, lits)
    header = rng.choice(["", "", "", f"extern char {syms[texts[0]]}[];", "/* none */"])
    return [src, NAME if rng.random() < .96 else "zz", header, rows, data]


def _wrap(source, name, header, rows, data):
    from decomprepair import target_string_repairs as m
    table = dict(map(tuple, data))
    return m.verified_variants(source, name, header, [tuple(r) for r in rows],
                               lambda symbol, length: (table.get(symbol, "").encode() + b"\0")[:length])


FUNCTIONS = {"target_string_repairs.variants": variants, "target_string_repairs.verified_variants": verified}
WRAPPERS = {"target_string_repairs.verified_variants": _wrap}
