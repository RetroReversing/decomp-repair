"""Generators for label_entry_initializer_repairs (tests/module_diff.py): a block with initialisers before a label that a goto enters."""
from . import common

NAMES = ["func_80001234", "foo", "bar"]
INITS = ["u8 *base = &table;", "s32 dst = 5;", "int k = 0x10;", "u8 *p = table + 4;", "const char *s = &name - 2;", "s32 q = f(1);",
         "unsigned int w = (u32) &data;", "s32 z = a + b;", "struct S *sp = &gS;", "s32 dst2 = (s32) 7;", "return x = 1;"]
STATEMENTS = ["dst = idx * 0x86;", "dst = idx * 3;", "x = base[idx];", "dst = n * 2; y = 1;", "", "dst = a * 4;", "x = *p;", "s = 1;"]


def source(rng, name):
    params = rng.choice(["u8 idx, s32 n", "s16 idx, s32 a", "int idx", "u16 idx, s32 b", "s32 idx"])
    inits = [("    " if rng.random() < .85 else "\t") + rng.choice(INITS) for _ in range(rng.randint(0, 3))]
    label = rng.choice(["L1", "L1", "L2", "case", "default"])
    lstate = rng.choice([" ", "", " " + rng.choice(STATEMENTS)])
    if rng.random() < .1:
        lstate = " ? 1 : 2;"
    inner = "\n".join(inits) + f"\n  {label}:{lstate}\n    " + rng.choice(["dst = idx * 0x86;", "x = base + dst;", "y = dst + p + k;", "w = sp + z;", ""])
    goto_in = f"    goto {label};\n" if rng.random() < .85 else ""
    goto_after = f"    goto {label};\n" if rng.random() < .15 else ""
    decl_before = rng.choice(["", "    s32 dst;\n"])
    mid = rng.choice(["", "    {\n        goto %s;\n    }\n" % label])
    body = f"{decl_before}    if (x) {{\n{goto_in}    }}\n{mid}    {{\n{inner}\n    }}\n{goto_after}"
    if rng.random() < .1:
        body += common.c_text(rng, 3)
    return f"void {name}({params}) {{\n{body}}}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"label_entry_initializer_repairs.variants": args}
