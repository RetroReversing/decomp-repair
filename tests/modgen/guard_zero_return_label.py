"""Generators for guard_zero_return_label (tests/module_diff.py): a whole-body null guard followed by the zero-return test."""


def guard(rng):
    t = rng.choice(["list != NULL", "list != 0", "list", "list!=NULL", "p->next != NULL", "x == NULL", "list != 1", "(list)"])
    return f"if ({t}) {{"


def zero(rng):
    t = rng.choice(["found == NULL", "!found", "found == 0", "found != NULL", "! found"])
    ret = rng.choice(["return 0;", "return 0 ;", "return 1;", "return  0;"])
    pre = rng.choice(["", "", "", "L1:\n    ", "a: b:\n  ", "x::y: "])
    return f"{pre}if ({t}) {{\n        {ret}\n    }}"


def args(rng):
    parts = []
    for _ in range(rng.randint(1, 2)):
        inner = "        found = search(list);\n" + rng.choice(["", "        if (found) {\n            return 1;\n        }\n", "        { z = 1; }\n"])
        block = f"    {guard(rng)}\n{inner}    }}"
        if rng.random() < .1:
            block += "\n    else { y = 2; }"
        mid = rng.choice(["\n    ", "\n    ", "\n\n    ", "\n    /* c */\n    "])
        parts.append(block + mid + zero(rng))
        if rng.random() < .5:
            parts.append("    z = found;\n    return 1;")
    pre = rng.choice(["", "", "    if (a)\n    ", "    while (x) {\n    ", ""])
    if pre.endswith("{\n    "):
        parts[0] = pre + parts[0] + "\n    }"
    elif pre:
        parts[0] = pre + parts[0].lstrip()
    body = "\n".join(parts)
    src = "int f(Node *list) {\n    Node *found;\n" + body + "\n}\n"
    if rng.random() < .05:
        src = src.replace("found;", "found; /* __guard_zero */", 1)
    if rng.random() < .05:
        src = "#if 1\n" + src + "#endif\n"
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"guard_zero_return_label.variants": args}
