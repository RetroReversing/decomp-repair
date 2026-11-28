"""Generators for volatile_stack_struct_drop (tests/module_diff.py)."""
from .wave3_m_common import func

FIELDS = ["int unused;", "int filter;", "s32 a;", "u8 b;", "unsigned int c;", "int *p;", "int arr[2];", "struct S s;", "int", "volatile int v;", "long long d;"]
ALIAS = ["sp14", "sp18", "sp1C", "filt"]


def variants(rng):
    fields = rng.sample(FIELDS, rng.randint(1, 4))
    if rng.random() < .75:
        fields = [f for f in fields if f not in ("int *p;", "int arr[2];", "struct S s;", "int", "volatile int v;")] or ["int filter;"]
    names = [f.rstrip(";").split()[-1] for f in fields]
    var = rng.choice(["stack", "frame", "s"])
    fs = rng.choice([" ", "\n        "]).join(fields)
    decl = f"    volatile struct {{ {fs} }} {var};\n"
    defs = ""
    for n in names:
        if rng.random() < .7:
            defs += f"    #define {rng.choice(ALIAS)} {var}.{n}\n"
    uses = ""
    for _ in range(rng.randint(0, 4)):
        uses += "    " + rng.choice(["sp14 = arg2;", "x = sp18 + sp1C;", f"y = {var}.{rng.choice(names + ['zzz'])};", f"z = &{var};", f"w = {var};",
                                    "filt++;", f"{var} . {rng.choice(names)} = 1;"]) + "\n"
    body = (decl + defs + uses).rstrip("\n")
    pre = rng.choice(["", "", "int sp14;\n", "#define sp18 3\n"])
    post = rng.choice(["", "", "void g(void) { sp14 = 1; }\n"])
    src = func(rng, body, pre=pre, post=post)
    return [src, "func_80001234" if rng.random() < .97 else "nothere"]


FUNCTIONS = {"volatile_stack_struct_drop.variants": variants}
