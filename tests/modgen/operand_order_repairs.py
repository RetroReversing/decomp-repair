"""Generators for operand_order_repairs (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

READS = ["a", "b", "p->x", "q.y", "arr[i]", "v", "w->next->k", "n", "FOO", "BAR", "x1"]
OPS = ["==", "!=", "<", "&&"]


def read(rng):
    return rng.choice(READS)


def stmt(rng):
    k = rng.choice([0, 0, 0, 0, 1, 2, 3, 3, 3, 4, 5, 6])
    sp = rng.choice([" ", "", "  "])
    if k == 0:
        return f"if ({read(rng)}{sp}{rng.choice(['==', '!='])}{sp}{read(rng)}) {{ x = 1; }}"
    if k == 1:
        return f"y = {rng.choice(['!', '', '-', '*'])}{read(rng)} {rng.choice(['==', '!='])} {read(rng)};"
    if k == 2:
        return f"z = {read(rng)} {rng.choice(['+', '-', '*', '&'])} {read(rng)} {rng.choice(['==', '!='])} {read(rng)} {rng.choice(['', '+ 1', '[0]', '++', '(', '->f'])};"
    if k == 3:
        return f"r = {rng.choice(['a', 'b', 'c', 'n', 'v'])}{sp}*{sp}{rng.choice(['a', 'b', 'c', 'n', 'v'])}{sp}*{sp}{rng.choice(['a', 'b', 'c', 'n', 'v'])}{rng.choice([';', ' + 1;', '[1];', '*d;', ' / 2;'])}"
    if k == 4:
        return f"r = f({read(rng)} == g({read(rng)}));"
    if k == 5:
        return f"/* {read(rng)} == {read(rng)} */"
    return common.c_text(rng, 4)


def variants(rng):
    decls = []
    for v in rng.sample(["a", "b", "c", "n", "v"], rng.randint(0, 5)):
        decls.append(rng.choice(["u32 %s;", "u32 %s;", "unsigned int %s;", "s32 %s;"]) % v)
    body = decls + [stmt(rng) for _ in range(rng.randint(0, 7))]
    if rng.random() < .08:
        body.append(rng.choice(["volatile int q;", "asm(\"nop\");"]))
    header = rng.choice(["", "", "", "#define FOO bar()\n", "#define BAR 1", "extern int a;"])
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name, header]


FUNCTIONS = {"operand_order_repairs.variants": variants}
