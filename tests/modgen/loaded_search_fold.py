"""Generators for loaded_search_fold (tests/module_diff.py): a table search carrying the loaded id in a local."""
from .wave3_m_common import func


def search(rng):
    ind = rng.choice(["    ", "\t", "  "])
    i, p, k = rng.choice([("id", "entry", "key"), ("v", "p", "k"), ("id", "id", "key")])
    pre = "".join(f"{ind}{rng.choice(['map', 'cnt', 'x'])} = {rng.choice(['tbl', '0', 'a + b'])};\n" for _ in range(rng.randint(0, 2)))
    hit = rng.choice(["found = 1; goto done;", "{ found = 1; }", f"found = {p};", "r = f(key);", f"{i} = 2;", "\n" + ind * 3 + "a = 1;\n" + ind * 2])
    brace = rng.choice([" {", "\n" + ind + "{"])
    do = rng.choice(["do {", "do\n" + ind + "{"])
    steps = "".join(f"{ind*2}map {rng.choice(['+=', '-=', '+='])} {rng.choice(['8', '4'])};\n" for _ in range(rng.randint(0, 2)))
    if rng.random() < .1:
        steps += f"{ind*2}z = 1;\n"
    op = rng.choice(["!=", "!=", "==", "<", ">", "<=", ">="])
    limit = rng.choice(["sentinel", "-1", "0", "7"])
    return (f"{ind}{i} = *{p};\n{pre}{ind}{do}\n{ind*2}{p} += {rng.choice(['4', '0x10', 'step'])};\n{ind*2}if ({k} == {i}){brace}\n"
            f"{ind*3}{hit}\n{ind*2}}}\n{ind*2}{i} = *{p};\n{steps}{ind}}} while ({i} {op} {limit});" if rng.random() < .92 else
            f"{ind}{i} = *{p};\n{ind}do {{\n{ind*2}{p} += 4;\n{ind*2}if ({k} == {i}) {{ x(); }}\n{ind*2}{i} = *{p};\n{ind}}} while ({i} != 0);")


def variants(rng):
    body = "\n".join(search(rng) for _ in range(rng.randint(1, 2)))
    if rng.random() < .5:
        body = body.replace("}\n    do", "}\n    while (0);\n    do", 0)
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "none"]


FUNCTIONS = {"loaded_search_fold.variants": variants}
