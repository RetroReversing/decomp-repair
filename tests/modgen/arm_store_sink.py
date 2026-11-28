"""Generators for arm_store_sink (tests/module_diff.py): list-insertion code, `p->f = q; if (c) { ...; goto next; } ...`."""
from . import common


def leave(rng):
    return rng.choice(["goto next;", "continue;", "break;", "return;", "return 0;", "goto next ;", "x = 1;"])


def sink_block(rng, ind="    "):
    store = rng.choice(["entry->next = cur;", "p[1] = q;", "*p = 3;", "a = b;", "entry->next = NULL;"])
    cond = rng.choice(["prev == NULL", "cur != 0", "prev->x == 0", "f(a)", "a[1] > 2", "!prev", "*q"])
    arm = rng.choice(["head = entry;", "head = entry;\n" + ind + "    z = 1;", ""])
    brace = rng.choice(["{", "{", " {", "{ "])
    rest = rng.choice(["prev->next = entry;", "prev->next = entry;\n" + ind + "foo();", "lab:", "x = 1;"])
    extra = ""
    if rng.random() < .15:
        extra = "\n" + ind + rng.choice(["next:", "// c", "    odd();"])
    close_ind = ind if rng.random() < .9 else ind + " "
    return (f"{ind}{store}\n{ind}if ({cond}) {brace}\n{ind}    {arm}\n{ind}    {leave(rng)}\n{close_ind}}}{extra}\n{ind}{rest}\n{ind}{leave(rng)}\n}}\n").replace("}\n}\n", "}\n", 1) if False else (
        f"{ind}{store}\n{ind}if ({cond}) {brace}\n{ind}    {arm}\n{ind}    {leave(rng)}\n{close_ind}}}{extra}\n{ind}{rest}\n{ind}{leave(rng)}\n")


def swap_block(rng, ind="    "):
    g = rng.choice(["head", "tail", "count"])
    return (f"{ind}{g} = {rng.choice(['entry', 'x + 1', 'a->b', 'v[2]', g + ' + 1'])};\n"
            f"{ind}{rng.choice(['entry->next = NULL;', 'p[0] = ' + rng.choice(['1', g]) + ';', '*q = 2;', 'k = 1;'])}\n"
            f"{ind}{rng.choice(['continue;', 'goto next;', 'return;', 'foo();'])}\n")


def variants(rng):
    ind = rng.choice(["    ", "    ", "  ", "\t"])
    blocks = []
    for _ in range(rng.randint(1, 3)):
        blocks.append(rng.choice([sink_block, swap_block, sink_block, swap_block])(rng, ind))
    if rng.random() < .3:
        blocks.append(common.c_text(rng, 5) + "\n")
    glob = "".join(f"extern {rng.choice(['s32', 'struct E *', 'int'])} {g};\n" for g in ["head", "tail", "count"] if rng.random() < .85)
    body = "".join(blocks)
    if rng.random() < .5:
        body = "    while (1) {\n" + body + "    }\n"
    return [glob + "void func_80001000(void) {\n" + body + "}\nvoid g(void) { x = 1; }\n", rng.choice(["func_80001000"] * 9 + ["missing"])]


FUNCTIONS = {"arm_store_sink.variants": variants}
