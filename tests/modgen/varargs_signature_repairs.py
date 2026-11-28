"""Generators for varargs_signature_repairs (tests/module_diff.py): m2c drafts that take the address of a spilled parameter, stores through `*(s32 *)(...)` and narrow pointers, with the target's home-slot spills and narrow stores; empty four-word leaf signatures."""

SPILLS = ["sw         $a1, 0x4($sp)", "sw         $a2, 0x8($sp)", "sw $a3, 0xC($sp)", "sw $a1, 4($sp)", "sw $a2, 0x08($sp)", "sw $a2, 0x4($sp)", "sw $s0, 0x8($sp)", "sw $a3, 012($sp)"]
STORES_ASM = ["sb         $zero, 0x0($v0)", "sh $t0, 0x0($v1)", "sw $t1, 0x0($a0)", "sb $t0, 0x4($v0)", "nop"]


def asm(rng):
    lines = [rng.choice(SPILLS) for _ in range(rng.randint(0, 3))]
    if rng.random() < .85:
        lines.append(rng.choice(["addiu      $sp, $sp, -0x20", "addiu $sp,$sp,-0x28"]))
    lines += [rng.choice(STORES_ASM) for _ in range(rng.randint(0, 2))]
    if rng.random() < .15:
        lines.insert(rng.randint(0, len(lines)), rng.choice(SPILLS))
    return "\n".join(lines) + rng.choice(["", "\n"])


def source(rng):
    n = rng.choice([3, 4, 4, 5])
    params = ["void *arg0", "s32 arg1", "s32 arg2", "s32 arg3", "s32 arg4"][:n]
    if rng.random() < .1:
        params[rng.randrange(n)] = "..."
    taken = rng.choice(["&arg2", "&arg2", "&arg1", "& arg3", "&arg0"])
    body = [f"        temp_v0 = g(h(arg0), arg1, {taken});"]
    if rng.random() < .15:
        body.append("        use(arg3);")
    store = rng.choice(["*(s32 *)(h(arg0) + temp_v0) = 0;", "*(s32 *)(buf + 4) = 1;", "*(s32 *) (x) = 2;", "y = *(s32 *)(z) == 0;"])
    ptrs = rng.choice(["", "    s8 *p;\n", "    u16 *p;\n    s32 *q;\n"])
    extra = rng.choice(["", "    *p = (s32) temp_v0;\n", "    *q = (s32) temp_v0;\n", "    *p = x;\n"])
    return (f"void f({', '.join(params)}) {{\n    s32 temp_v0;\n{ptrs}\n    if (arg0 != NULL) {{\n" + "\n".join(body)
            + f"\n        if (temp_v0 >= 0) {{\n            {store}\n        }}\n    }}\n{extra}}}\n")


def args(rng):
    return [source(rng), "f" if rng.random() < .95 else "g", asm(rng) if rng.random() < .95 else rng.choice([None, ""])]


def leaf(rng):
    t = lambda: rng.choice(["s32", "u32", "M2C_UNK", "s16"])
    n = rng.choice([4, 4, 4, 3, 5])
    sig = ", ".join(f"{t()} arg{i}" for i in range(n))
    body = rng.choice(["", "\n", "  ", "    return;\n", "    x = 1;\n"])
    return [f"void f({sig}) {{{body}}}\n", "f" if rng.random() < .95 else "g"]


def stores(rng):
    return args(rng)


FUNCTIONS = {"varargs_signature_repairs.variants": args, "varargs_signature_repairs.store_widths": stores, "varargs_signature_repairs.empty_home_leaf": leaf}
