"""Generators for pointer_pair_loop (tests/module_diff.py): `label: if (c) { A } else { B; base += S; mark += S; if (d) goto label; }`
record scans with a second pointer made from the first (`mark = base + K;`), halfword sentinel locals, and the shapes that refuse (jumps in the arms,
unrelated steps, pointer used after the loop, address taken, octal-looking literals that make Python raise)."""
NAME = "func_80001234"


def lit(rng, n):
    return rng.choice([str(n), hex(n), f"{n}u", f"0x{n:X}", f"{n}U"]) if rng.random() < .85 else rng.choice([f"0{n}", str(n), "00"])


def variants(rng):
    base, mark, key = rng.choice([("base", "mark", "key"), ("p", "q", "k"), ("cur", "next", "tag")])
    step = rng.choice([0x1C, 0x1C, 8, 12])
    offset = rng.choice([2, 4, 2, 0x10])
    label = rng.choice(["again", "block_75", "L"])
    then = []
    for _ in range(rng.randint(1, 4)):
        then.append(rng.choice([
            f"use(*(u16 *)({mark} + 2));", f"*(u16 *)({mark} + 6) = 1;", f"(*(u16 *){mark})++;", f"use({base});", f"{base} += 8;",
            f"use(*(u8 *)({mark} + {lit(rng, 3)}));", f"x = *(u16 *)({mark} + 0x10);", f"{base} += {lit(rng, 4)};", f"use({mark});",
            "x++;", f"*(u32 *){base} = x;",
        ]))
    if rng.random() < .6:
        then.insert(rng.randint(0, len(then)), f"{base} += 8;")
    sentinel = rng.choice([f"(u16) {key} != 0xffff", f"{key} != 0xffff", f"(u16){key} != 0xFFFF", f"{key} != 0", f"(u16) {key} != 0x1234"])
    rest = [f"{base} += {lit(rng, step)};", f"{key} = *(u16 *){base};", f"{mark} += {lit(rng, step) if rng.random() < .9 else lit(rng, 8)};"]
    if rng.random() < .15:
        rest.insert(rng.randint(0, 2), rng.choice(["x--;", "if (z) { y(); }", "continue;", "g(1);"]))
    rng.shuffle(rest) if rng.random() < .15 else None
    if rng.random() < .1:
        then.append(rng.choice(["break;", "goto out;", "return;"]))
    ty = rng.choice(["u32"] * 5 + ["s32", "int", "u16", "unsigned int"])
    pty = rng.choice(["u8 *", "u8 *", "char *", "void *", "s32 *"])
    init = f"    {mark} = {base} + {lit(rng, offset)};\n" if rng.random() < .93 else ""
    after = rng.choice([""] * 8 + [f"    use({mark});\n", f"    use({base});\n"])
    cond = rng.choice([f"{key} == wanted", f"{key} == wanted", f"{key} == {mark}", "x"])
    decl = f"    {pty}{base};\n    {pty}{mark};\n    {ty} {key};\n    int x;\n"
    if rng.random() < .1:
        decl = decl.replace(f"{pty}{mark};", f"{pty}{mark}, {pty}tmp;")
    body = "".join("        " + s + "\n" for s in then)
    tail = "".join("        " + s + "\n" for s in rest)
    src = (f"void {NAME}(u8 *first, u16 wanted) {{\n{decl}    {base} = first;\n{init}    {key} = *(u16 *){base};\n{label}:\n"
           f"    if ({cond}) {{\n{body}    }} else {{\n{tail}        if ({sentinel}) goto {label};\n    }}\n{after}}}\n")
    if rng.random() < .08:
        src = src.replace("goto", "goto ", 1).replace(f"    }}\n{after}}}", f"    }}\n    {label}2:\n{after}}}", 1)
    return [src, NAME if rng.random() < .96 else "zz"]


FUNCTIONS = {"pointer_pair_loop.variants": variants}
