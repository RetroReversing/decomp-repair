"""Generators for focused_lifetime_repairs (tests/module_diff.py): stores of constants, assignment chains and member sums."""
NAMES = ["f", "func_80001000"]


def variants(rng):
    name = rng.choice(NAMES)
    ind = rng.choice(["  ", "    "])
    lines = [f"{ind}{rng.choice(['s32', 'int', 'u32', 'u16', 'char'])} a;", f"{ind}{rng.choice(['s32', 'int', 'u32'])} b;", f"{ind}{rng.choice(['s32', 'int', 'u32'])} c;"]
    if rng.random() < .15:
        lines.append(f"{ind}int *a2;")
    for _ in range(rng.randint(1, 5)):
        kind = rng.randrange(7)
        if kind == 0:
            lines.append(f"{ind}p->{rng.choice(['x', 'y'])} = {rng.choice(['1', '0x10', '0', '0x80000000', '2147483647', '0x7fffffffU', '4294967296', '99999999999999999999999999999999999999999'])};")
        elif kind == 1:
            lines.append(f"{ind}a = b = {rng.choice(['c << 2', 'arr[3] << 5', 'c << 32', 'c << 31', 'c + 1', 'q[ 0x2 ] << 12', 'c<<1'])};")
        elif kind == 2:
            lines.append(f"{ind}if ((a = b = c << 3) != 0) {{ x = 1; }}")
        elif kind == 3:
            lines.append(f"{ind}x = p->v + n;")
        elif kind == 4:
            lines.append(f"{ind}y = f(p->v + n, 1);")
        elif kind == 5:
            lines.append(f"{ind}q->r = p->v + n, z = 0;")
        else:
            lines.append(f"{ind}if (x) p->x = 5;")
    if rng.random() < .05:
        lines.append(f"{ind}volatile int v;")
    if rng.random() < .1:
        lines.append(f"{ind}repair_store_value = 1;")
    source = f"void {name}(struct S *p, int n)\n{{\n" + "\n".join(lines) + "\n}\n"
    return [source, name if rng.random() < .97 else "zz"]


FUNCTIONS = {"focused_lifetime_repairs.variants": variants}
