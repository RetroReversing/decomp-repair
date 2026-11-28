"""Generators for volatile_read_inline_repairs: a function with `x = *(volatile u16 *)((char *)p + 0x2C);` followed by
stores to the same object and a call using the local, with the breaking variants (other object, call between, overlap, braces)."""
from . import common

READ_TYPES = ["u8", "s16", "u16", "s32", "u32", "f32", "unsigned", "unsigned int", "unsigned  char", "float", "u64", "int"]
OFFSETS = ["0x2C", "0x2c", "44", "8", "0", "010", "0X10", "00"]
MIDDLE = ["    *(u16 *)((char *)p + 0x30) = 1;", "    *(u8 *)((char *)(p) + 0x2C) = 1;", "    (*(volatile u32 *)((char *)p + 4)) = 2;",
          "    *(u16 *)((char *)q + 0x2C) = 3;", "    t = 5;", "    t = bar(1);", "    *(u32 *)((char *)p + 0x2A) = 3;",
          "    if (t) {", "    }", "    t += 1;", "    *(u32 *)((char *)p + 0x2C) = bar();", "    p->x = 3;", "    *(u8 *)((char *)p + 010) = 1;",
          "    *(u16 *)((char *)p + 0x2C + 2) = 1;"]
USES = ["    func(a, x, b);", "    func(x);", "    y = x;", "    func(x, x);", "    x = func(1);", "    func(a, (u8)x);", "    func(x) { }", "    func(y);"]


def args(rng):
    local = rng.choice(["x", "x", "val", "x"])
    ty = rng.choice(READ_TYPES[:6] if rng.random() < .8 else READ_TYPES)
    base = rng.choice(["p", "p", "q"])
    br = rng.choice(["(p)", "p", "(p)"]).replace("p", base)
    read = f"{rng.choice(['    ', '\t', ''])}{local} = *(volatile {ty} *)((char *){br} + {rng.choice(OFFSETS if rng.random() < .15 else OFFSETS[:5])});"
    read = read.replace("((char *)(" + base + ") +", "((char *)(" + base + ") +")
    lines = [read] + [rng.choice(MIDDLE[:5] if rng.random() < .75 else MIDDLE) for _ in range(rng.randint(0, 3))] + [rng.choice(USES[:3] if rng.random() < .7 else USES).replace("x", local)]
    if rng.random() < .15:
        lines.append(rng.choice(USES).replace("x", local))
    if rng.random() < .1:
        lines.insert(rng.randint(0, len(lines)), common.c_text(rng, 4))
    sep = rng.choice(["\n", "\n", "\r\n"]) if rng.random() < .05 else "\n"
    name = rng.choice(["func_80001", "func_80001", "other"])
    src = f"void func_80001(void *p, void *q) {{\n    s32 t;\n{sep.join(lines)}\n}}\n"
    return [src, name]


FUNCTIONS = {"volatile_read_inline_repairs.variants": args}
