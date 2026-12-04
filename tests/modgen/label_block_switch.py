"""Generators for label_block_switch (tests/module_diff.py): the module's own compare tree mutated, and random trees of
conditions over one variable that jump to one labelled block."""
from modgen.common import mutate, test_constants

SOURCE = test_constants("label_block_switch")["SOURCE"]
EDITS = [("tag != 2", "tag != 3"), ("!(tag >= 3)", "tag < 3"), ("tag != 0", "tag != 1"), ("inline_fn(tag == 4) || (tag == 8)", "inline_fn(tag == 4 || tag == 8)"),
         ("tag == 8", "tag == 010"), ("tag == 8", "tag == 0x8"), ("tag == 8", "tag == 8u"), ("tag == 8", "tag == 8 && tag != 9"), ("tag == 8", "(s32) tag == 8"),
         ("tag == 8", "tag & 8"), ("tag == 8", "arg0 == 8"), ("tag == 8", "!tag"), ("tag == 8", "tag < 70"), ("tag == 8", "tag >> 1 == 4"),
         ("tag == 8", "tag - 8 == 0"), ("tag == 8", "1 < tag < 3"), ("tag == 8", "inline_fn()"), ("tag == 8", "tag == 8 || nor"),
         ("            goto block_9;\n            }", "            goto block_9;\n            }\n            other(arg0);"),
         ("block_9:\n        refresh(arg0);", "block_9:\n        refresh(arg0);\n        more(arg0);"), ("    done(arg0);\n", ""),
         ("else\n            if (", "else if ("), ("goto block_9;\n        }\n    }\n    else", "goto block_8;\n        }\n    }\n    else"),
         ("    else\n    {\n        block_9:", "    else\n    {\n        stray: block_9:"), ("tag != 2", "tag > 1 && tag < 9 || tag == 20"),
         ("f(void *arg0", "g(void *arg0")]
CONDS = ["tag == 1", "tag != 4", "tag < 3", "tag >= 10", "!(tag == 2)", "tag == 2 || tag == 5", "tag > 0 && tag < 6", "inline_fn(tag == 7)",
         "(u8) tag == 3", "tag", "!tag", "tag == 0x10", "tag + 1 == 3", "tag < 3 + 4", "(tag == 1) == 0", "tag == 12 || (tag == 20)"]


def tree(rng, depth, ind):
    pad = "    " * ind
    out = []
    for _ in range(rng.randint(1, 2)):
        k = rng.random()
        if depth > 0 and k < .55:
            out += [f"{pad}if ({rng.choice(CONDS)})", f"{pad}{{"] + tree(rng, depth - 1, ind + 1)
            out.append(f"{pad}}}")
            if rng.random() < .6:
                out += [f"{pad}else", f"{pad}{{"] + tree(rng, depth - 1, ind + 1) + [f"{pad}}}"]
        elif k < .85:
            out.append(f"{pad}goto L;")
        elif k < .93:
            out.append(f"{pad}work();")
        else:
            out += [f"{pad}{{", f"{pad}    goto L;", f"{pad}}}"]
    return out


def random_tree(rng):
    body = ["    if (" + rng.choice(CONDS) + ")", "    {"] + tree(rng, 2, 2) + ["    }", "    else", "    {", "        L:", "        refresh(a);"]
    if rng.random() < .2:
        body.append("        more(a);")
    body += ["    }", "    done(a);"]
    return "void f(void *a, s16 tag)\n{\n" + "\n".join(body) + "\n}\n"


def variants(rng):
    src = random_tree(rng) if rng.random() < .6 else mutate(rng, SOURCE, EDITS, rounds=(0, 1, 1, 2, 3))
    return [src, "f" if rng.random() < .97 else "g"]


FUNCTIONS = {"label_block_switch.variants": variants}
