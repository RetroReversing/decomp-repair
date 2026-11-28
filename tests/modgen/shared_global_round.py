"""Generators for shared_global_round (tests/module_diff.py): two adjacent round-ups `y = ((u32) (g + K) >> 4) * 0x10;` of one global, with
the refusals (different globals, shifts or tails, local instead of extern, equal destinations) and a few leading-zero offsets."""
NAME = "func_80001234"


def variants(rng):
    g = rng.choice(["heap", "D_80001000", "gHeap"])
    names = rng.sample(["buffer", "table", "p", "q", "heap", "D_80001000"], 2)
    ks = [rng.choice(["0xF", "0x7D0F", "15", "0x1F", "32015", "0xFFF", "007" if rng.random() < .1 else "0x10"]) for _ in range(2)]
    n = rng.choice(["4", "4", "4", "0x4"])
    back = rng.choice(["* 0x10", "* 0x10", "<< 4", "* 16"])
    ind = rng.choice(["    ", "  ", "\t"])

    def row(y, k, gg=g, nn=n, bb=back):
        return f"{ind}{y} = ((u32) ({gg} + {k}) >> {nn}) {bb};\n"
    r1 = row(names[0], ks[0])
    r2 = row(names[1] if rng.random() < .95 else names[0], ks[1], gg=g if rng.random() < .93 else "other", nn=n if rng.random() < .95 else "5", bb=back if rng.random() < .95 else "* 8")
    mid = rng.choice(["", "", "", f"{ind}x = 1;\n"])
    ext = rng.choice([f"extern u8 *{g};\n"] * 8 + [f"u8 *{g};\n", f"extern u8 *{g}[3];\n", ""])
    local = rng.choice(["", "", f"    u8 *{g};\n"]) if rng.random() < .1 else ""
    src = f"{ext}void {NAME}(u8 *a) {{\n{local}{r1}{mid}{r2}    use(a);\n}}\n" if mid == "" else f"{ext}void {NAME}(u8 *a) {{\n{local}{mid}{r1}{r2}}}\n"
    if rng.random() < .1:
        src = src + src.replace(NAME, "other")
    return [src, NAME if rng.random() < .95 else "zz"]


FUNCTIONS = {"shared_global_round.variants": variants}
