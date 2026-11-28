"""Generators for record_slot_stores (tests/module_diff.py): `extern Rec table[];` arrays, runs of member writes, held-test ifs, slot pointers."""
from . import common

TABLES = ["table", "gRecs", "D_80001000"]
MEMBERS = ["count", "total", "flags", "x"]
INDEX = ["i", "idx + 1", "(j)", "a[2]", "3", " k "]


def write(rng, t, i):
    m = rng.choice(MEMBERS)
    k = rng.random()
    if k < .25:
        return f"{t}[{i}].{m}++;"
    if k < .4:
        return f"{t}[{i}].{m}--;"
    if k < .6:
        return f"{t}[{i}].{m} {rng.choice(['+', '-', '&', '|', '^'])}= {rng.choice(['1', 'v', 'v * 2', '(x)'])};"
    if k < .8:
        return f"{t}[{i}].{m} = {rng.choice(['0', '-1', '0x10', 'v + 1', '1.0f', 'x == 2'])};"
    return f"{t}[{i}].{m} == 1;"


def run(rng, ind, depth):
    t, i = rng.choice(TABLES), rng.choice(INDEX)
    out = [ind + write(rng, t, i)]
    for _ in range(rng.randint(0, 3)):
        out.append(ind + write(rng, t if rng.random() < .9 else rng.choice(TABLES), i if rng.random() < .9 else rng.choice(INDEX)))
    return "\n".join(out) if rng.random() < .7 else " ".join(x.strip() for x in out).join([ind, ""])


def held(rng, ind, depth):
    t, i, m = rng.choice(TABLES), rng.choice(INDEX), rng.choice(MEMBERS)
    read = f"{t}[{i}].{m}"
    cond = rng.choice([f"(u32) ({read} - 6) < 6", f"{read} == 3", f"{read} > {read}", "x", f"({read}) && y"])
    inner = rng.choice([f"{read}++;", f"{read}--;", f"{read} += 2;", f"{read} -= v;", f"{read} = 3;", f"{read} |= 1;"])
    after = [ind + "    " + body(rng, ind + "    ", depth + 1) for _ in range(rng.randint(0, 2))]
    tail = rng.choice(["", "", " else { x = 1; }", "\n" + ind + "else x = 2;"])
    gap = rng.choice(["\n" + ind + "{\n", " {\n", " { "])
    return f"{ind}if ({cond}){gap}{ind}    {inner}\n" + "\n".join(after) + f"\n{ind}}}{tail}"


def body(rng, ind, depth):
    k = rng.random()
    if depth > 2 or k < .3:
        return rng.choice(["x = 1;", "foo(i);", "// table[i].count++;", 's = "table[i].x = 1;";'])
    if k < .6:
        return run(rng, ind, depth).strip()
    if k < .8:
        t, i = rng.choice(TABLES), rng.choice(INDEX)
        return f"{rng.choice(['Rec', 'Rec', 'Other'])} *{rng.choice(['p', 'q'])} = &{t}[{i}];"
    return held(rng, ind, depth).strip()


def source(rng, name):
    decls = [f"extern {rng.choice(['Rec', 'Rec', 'Other'])} {t}{rng.choice(['[]', '[100]', '[ N ]', '[ ]'])};" for t in rng.sample(TABLES, rng.randint(1, 3))]
    lines = []
    for _ in range(rng.randint(1, 5)):
        ind = "    "
        k = rng.random()
        lines.append(run(rng, ind, 0) if k < .4 else held(rng, ind, 0) if k < .65 else
                     ind + f"Rec *p = &{rng.choice(TABLES)}[{rng.choice(INDEX)}];" if k < .8 else ind + body(rng, ind, 1))
    pre = "\n".join(decls)
    if rng.random() < .05:
        lines.append("    __repair_slot = 0;")
    brace = rng.choice([" {", "\n{"])
    return f"{pre}\nvoid {name}(s32 v){brace}\n" + "\n".join(lines) + "\n}\n"


def args(rng):
    name = rng.choice(["func_80001234", "foo"])
    return [source(rng, name), name if rng.random() < .95 else "other"]


FUNCTIONS = {"record_slot_stores.variants": args}
