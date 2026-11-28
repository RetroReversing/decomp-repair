"""Generators for call_index_split_repairs (tests/module_diff.py): m2c's `ptr = ((idx) * N) + sym; call(); *ptr` pointer."""


def variants(rng):
    elem = rng.choice(["u16", "s16", "u8", "s32", "f32", "struct Foo", "unsigned int", "int", "short"])
    size = {"u16": 2, "s16": 2, "u8": 1, "s32": 4, "f32": 4, "unsigned int": 4, "int": 4, "short": 2}.get(elem, 4)
    mult = rng.choice([str(size)] * 6 + [str(size * 2), hex(size), "04"])
    index = rng.choice(["arg0 & 0xF", "a", "arg0 + b", "a & 3", "x"] * 2 + ["arg0 & 0xF", "a", "arg0 + b", "a & 3", "a ^ 1", "i * 2 /* c */", "x", "0x10", "f(a)", "a++"])
    ptr = rng.choice(["temp_s0", "p"])
    lines = [f"    {rng.choice(["unsigned ", ""]) if elem in ("short", "int") else ""}{elem} *{ptr};"] if rng.random() < .93 else []
    lines += ["    s32 old;"]
    lines.append(f"    {ptr} = (({index}) * {mult}) + {rng.choice(['D_80112EBE', 'tab'])};")
    if rng.random() < .95:
        lines.append(rng.choice(["    func_8008C0D4();", "    g(1);", "    x = g(3);", "    x = 3;"] * 3 + ["    x = 3;"]))
    uses = [rng.choice([f"    old = *{ptr};", f"    *{ptr} = arg1;", f"    old = * {ptr};", f"    old = {ptr}[1];", f"    q = {ptr};"] * 3 if rng.random() < .1 else [f"    old = *{ptr};", f"    *{ptr} = arg1;"]) for _ in range(rng.randint(1, 3))]
    if rng.random() < .1:
        uses.append(f"    {ptr} = 0;")
    if rng.random() < .2:
        lines.append(rng.choice(["    a = 5;", "    b++;", "    arg0 += 1;", "    i = 2;"]))
    lines += uses
    src = "void f(s32 arg0, s32 arg1)\n{\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("old", "__repair_index", 1)
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"call_index_split_repairs.variants": variants}
