"""Generators for indexed_record_paired_reads: m2c's address temporary read twice (byte at 0xA, float at 0xC) plus the target's assembly.
Mostly the good shape with at most one perturbation, so the rewrite and each refusal are reached."""
NAMES = ["f", "func_80001234"]
PERTURB = ["mul", "ptr", "byte", "field", "call", "sizeof", "extra", "volatile", "flags", "asmreg", "asmoff", "asmbyte", "far", "noasm", "typename", "twice", "cmp"]


def source(rng, name, p):
    addr = rng.choice(["address", "temp_v0"])
    off = rng.choice(["0x60", "96", "0x4"])
    mul = "0x20" if p == "mul" else rng.choice(["0x10", "16"])
    ptr = "u8 *" if p == "ptr" else rng.choice(["u8 **", "u8 *"] if False else ["u8 **"])
    byte = ("(u8)(((u8 *)%s)[0xB])" if p == "byte" else rng.choice(["(u8)(((u8 *)%s)[0xA])", "(u8)(((u8 *)%s)[10])"])) % addr
    field = f"M2C_FIELD({addr}, f32 *, 0x10)" if p == "field" else rng.choice([f"M2C_FIELD({addr}, f32 *, 0xC)", f"M2C_FIELD({addr}, f32 *, 12)"])
    expr = {"call": f"change(voice) * {field}", "sizeof": f"{field} * sizeof(int)", "cmp": f"{field} == y ? 1 : 2", "twice": f"x++ * {field}"}.get(
        p, rng.choice([f"M2C_FIELD(voice, f32 *, 0x28) * {field}", f"{field}", f"{field} + 1.0f"]))
    extra = {"extra": f" use({addr});", "volatile": " volatile int z;"}.get(p, "")
    tn = "typedef int __repair_indexed_pair;\n" if p == "typename" else ""
    return (f"{tn}\nvoid {name}(void *root, int index, void *voice) {{\n    void *{addr};\n    int mix;\n    float pitch;{extra}\n"
            f"    {addr} = *({ptr})((u8 *) root + {off}) + index * {mul};\n    mix = {byte};\n    pitch = {expr};\n}}\n")


def asm(rng, p):
    rows = [rng.choice(["sll $v0, $s5, 4", "addu $v0, $v0, $v1", "nop", "/* 1 2 */ addu $v0, $v0, $v1"]) for _ in range(rng.randint(1, 3))]
    reg = "$v0"
    off = "0x10" if p == "asmoff" else rng.choice(["0xc", "12", "0xC"])
    rows.append(rng.choice([f"lwc1 $f0, {off}({reg})", f"LWC1 $f0, {off}({reg})", f"/* c */ lwc1 $f0,\t{off}({reg})"]))
    for _ in range(rng.randint(0, 9 if p == "far" else 3)):
        rows.append(rng.choice(["mul.s $f20, $f20, $f0", "nop"]))
    if p == "far":
        rows.extend(["nop"] * 8)
    rows.append("lbu $s0, 0xb($v0)" if p == "asmbyte" else "lbu $s0, 0xa($v1)" if p == "asmreg" else rng.choice(["lbu $s0, 0xa($v0)", "lbu $s0, 10($v0)", "LBU $s0, 0xA($v0)"]))
    return ("\n" if rng.random() < .9 else "\r\n").join(rows)


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB + [None] * 12)
    flags = [] if p == "flags" else rng.choice([["-mgp32"], ["-mgp32", "-O2"]])
    return [source(rng, name if rng.random() < .97 else "other", p), name, "" if p == "noasm" else asm(rng, p), flags]


FUNCTIONS = {"indexed_record_paired_reads.variants": args}
