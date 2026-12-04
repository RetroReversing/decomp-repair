"""Generators for param_mask_repairs: a narrow unsigned parameter read (or written/addressed) in the body."""
TYPES = ["u16", "u8", "unsigned short", "unsigned char", "u16", "s32", "int"]


def variants(rng):
    n = rng.choice([1, 1, 2, 3])
    names = rng.sample(["a", "arg0", "idx", "n"], n)
    params = ", ".join(f"{rng.choice(TYPES)} {x}" for x in names)
    if rng.random() < .04:
        params = rng.choice(["void", "", "u16 a, ", "u8 *p", "u16"])
    tgt = names[0]
    lines = [f"s32 {rng.choice(['f', 'f', 'f', 'g'])}({params}) {{", "    s32 i;", "    s32 t;"]
    for _ in range(rng.randint(1, 4)):
        lines.append("    " + rng.choice([
            f"t = {tgt} * 100;", f"i = {tgt} + 1;", f"t = i + {tgt};", f"use({tgt}, i);", f"t = x.{tgt};", f"t = p->{tgt};",
            f"t = {tgt}x + 1;", f"i = {tgt} << 2;", f"t = arr[{tgt}];", f"i = t = {tgt};"]))
    if rng.random() < .15:
        lines.append("    " + rng.choice([f"{tgt}++;", f"{tgt} = 3;", f"{tgt} += 1;", f"use(&{tgt});", f"--{tgt};", f"t = {tgt} == 1;", f"t = {tgt} & 3;"]))
    lines.append("    return t;")
    lines.append("}")
    src = "\n".join(lines) + "\n"
    if rng.random() < .05:
        src = "#define A 1\n" + src.replace("{", "{\n#if A", 1)
    return [src, rng.choice(["f"] * 12 + ["g", "zz"])]


FUNCTIONS = {"param_mask_repairs.variants": variants}
