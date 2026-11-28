"""Generators for guard_counter_init_hoist (tests/module_diff.py): guarded do-while loops whose block starts with `i = 0;`,
counters declared wide, read masked or not, address-taken or named in the guard."""
from . import common


def variants(rng):
    counter = rng.choice(["i", "var_s0", "cnt"])
    kind = rng.choice(["s32", "s32", "int", "u32", "unsigned int", "register s32", "s16", "u16", "unsigned short", "f32"])
    decls = [f"    {kind} {counter};", "    s32 n;", "    s32 flag;"]
    rng.shuffle(decls)
    blocks = []
    for _ in range(rng.randint(1, 3)):
        guard = rng.choice([f"flag < n", f"flag < n", f"n > 0", f"{counter} < n", "n", "f(flag)"])
        init = rng.choice([f"{counter} = 0;", f"{counter} = 0;", f"{counter} = 1;", "q = 0;", f"{counter}=0 ;"])
        read = rng.choice([f"({counter} & 0xFFFF)", f"(({counter} & 0xFFFF))", f"((int) {counter} & 0xFFFF)", f"{counter} & 0xFFFF",
                           f"{counter}", f"({counter} & 0xFF)", f"((int){counter}) & 0xffff", f"((s32) {counter} & 0xFFFF)"])
        step = rng.choice([f"{counter} += 1;", f"{counter}++;", f"{counter} += 2;", f"{counter} = {counter} + 1;"])
        extra = rng.choice(["", "", f"        g(&{counter});\n", f"        h({counter});\n", f"        x = {read} + 1;\n"])
        loop = f"        do {{\n{extra}        a[{read}] = 0;\n        {step}\n        }} while ({read} < n);\n"
        blocks.append(f"    if ({guard}) {{\n        {init}\n{loop}    }}\n")
        if rng.random() < .3:
            blocks.append(rng.choice(["    x = 1;\n", f"    z = {counter};\n", f"    {counter} = 0;\n"]))
    asm = "    __asm__(\"nop\");\n" if rng.random() < .05 else ""
    src = "void func_80001000(int *a) {\n" + "\n".join(decls) + "\n" + asm + "".join(blocks) + "}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 5)
    return [src, rng.choice(["func_80001000"] * 12 + ["missing"])]


FUNCTIONS = {"guard_counter_init_hoist.variants": variants}
