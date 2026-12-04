"""Generators for normalized_phase_split (tests/module_diff.py): the module's test source (a declarator list, a macro that reads a
local, a nested walk with a reused pointer) mutated so normalisation, single splits and chains fire and decline."""
from . import common

SOURCE = common.test_constants("normalized_phase_split")["SOURCE"]
EDITS = [
    ("    void *cur, *child, *grand, *tmp;", "    void *cur;\n    void *child, *grand;\n    void *tmp;"),
    ("    void *cur, *child, *grand, *tmp;", "    void *cur, *child;\n    void **grand, *tmp;"),
    ("    void *cur, *child, *grand, *tmp;", "    unsigned char *cur, *child, *grand, *tmp;"),
    ("    void *cur, *child, *grand, *tmp;", "\tvoid * cur , * child ,*grand, *tmp;"),
    ("    void *cur, *child, *grand, *tmp;", "    return *cur, *child, *grand, *tmp;"),
    ("    void *cur, *child, *grand, *tmp;", "    void *cur, *child, *grand, *tmp; s32 n, m;"),
    ("#define NF ((found ^ 1) & 1)", "#define NF (found ^ 1) & 1"), ("#define NF ((found ^ 1) & 1)", "#define NF found"),
    ("#define NF ((found ^ 1) & 1)", "#define NF ((found ^ 1) & 1) \\"), ("#define NF ((found ^ 1) & 1)", "#define NF(x) ((found ^ x) & 1)"),
    ("#define NF ((found ^ 1) & 1)", "#define NF 1"), ("#define NF ((found ^ 1) & 1)", "#define NF ((found ^ 1) & 1) /* c */"),
    ("#define NF ((found ^ 1) & 1)", "#define NF ((found ^ 1) & 1)\n#define NG ((found ^ 1) & 3)"),
    ("& NF)", "& NF & NF)"), ("& NF)", ")"), ("    return cur;", "    return NF + cur;"),
    ("    tmp = F(arg, void *, 0x44);", "    tmp = F(arg, void *, 0x48);\n    F(tmp, s32, 1) = 9;\n    tmp = F(arg, void *, 0x44);"),
    ("    cur = F(arg, void *, 0x24);", "    if (found) cur = F(arg, void *, 0x24);"), ("    return cur;", "    return tmp;"),
    ("    child = F(cur, void *, 0x58);", "    child = F(cur, void *, 0x58);\n    cur = child;"), ("    found = 0;", "    found = 0;\n    goto skip;\nskip:"),
    ("walk", "wolk"), ("void *arg", "void *arg, void *x"), ("    s32 found;", "    s32 found, other;"), ("    tmp = F(arg, void *, 0x40);", "    tmp = F(arg, void *, 0x40); tmp = F(arg, void *, 0x41);"),
]
HEADERS = ["", "", "", "", "#define K 1", "#include \"x.h\"", "typedef int s32;", "#define cur c"]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 1, 1, 2, 3))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, rng.choice(["walk"] * 19 + ["g"]), rng.choice(HEADERS)]


def normalize_args(rng):
    return args(rng)[:2]


FUNCTIONS = {"normalized_phase_split.variants": args, "normalized_phase_split.normalize": normalize_args}
