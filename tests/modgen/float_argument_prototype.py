"""Generators for float_argument_prototype (tests/module_diff.py): prototypes with integer-typed parameters, calls passing float bit
patterns, and o32 assembly whose `lui`/`ori` pairs (or `$zero` copies) build those bits in `$a1`-`$a3`; with the profile flags."""

BITS = [0x4542B000, 0x451EA000, 0x4423C000, 0x41A00000, 0x3F000000, 0x40490FDB, 0x3F800000, 0x461C4000, 0x7F800000, 0x12345678, 0x00000000, 0x3DCCCCCD]
TYPES = ["M2C_UNK", "s32", "u32", "int", "f32", "unsigned int", "s32 arg", "f64", "const s32", "long x"]


def lit(rng, v):
    return rng.choice([hex(v).upper().replace("0X", "0x")] * 4 + [str(v), f"{hex(v)}u", f"-{v}", f"(s32){hex(v)}", "0", "0x0", "arg1", "010"] if v else ["0", "0x0", "0", "arg1"])


def asm_for(rng, calls, callee):
    out = []
    for args in calls:
        for pos in (1, 2, 3):
            v = args[pos - 1]
            reg = f"$a{pos}"
            if v == 0:
                out.append(rng.choice([f"addu {reg}, $zero, $zero", f"move {reg}, $zero", f"addu {reg}, $a1, $zero" if pos > 1 else "nop"]))
            elif rng.random() < .93:
                if rng.random() < .5:
                    out.append(f"lui {reg}, (0x{v:X} >> 16)")
                    if v & 0xFFFF:
                        out.append(f"ori {reg}, {reg}, (0x{v:X} & 0xFFFF)")
                else:
                    out.append(f"lui {reg}, 0x{v >> 16:X}")
                    if v & 0xFFFF:
                        out.append(f"ori {reg}, {reg}, 0x{v & 0xFFFF:X}")
        out += [rng.choice(["addiu $a0, $zero, 0xA", "nop"]), f"jal {callee}", rng.choice(["sw $zero, 0x18($sp)", "nop", "move $a2, $zero", "lui $a2, 0x4000"])]
        if rng.random() < .1:
            out.insert(rng.randint(0, len(out)), rng.choice([".L1:", "beqz $v0, .L1", "sw $a1, 0($sp)", "addu $a1, $a2, $zero", "jalr $t9"]))
    return "\n    ".join(["glabel f"] + out + ["endlabel f"]) + "\n"


def args(rng):
    callee = rng.choice(["h", "h", "g"])
    n = rng.randint(3, 6)
    ptypes = [rng.choice(TYPES[:4] * 3 + TYPES) for _ in range(n)]
    proto = f"{rng.choice(['M2C_UNK', 'void', 'f32'])} {callee}({', '.join(ptypes)});"
    if rng.random() < .1:
        proto = f"void {callee}();"
    if rng.random() < .08:
        proto = proto.replace(")", ", ...)")
    pool = [b for b in BITS]
    base = [rng.choice(pool) for _ in range(3)]
    calls = []
    for _ in range(rng.choice([1, 2, 2, 3])):
        a = base if rng.random() < .6 else [rng.choice(pool) for _ in range(3)]
        calls.append(list(a))
    text = []
    for a in calls:
        extra = [rng.choice(["5", "6", "x"]) for _ in range(max(0, (n if proto.count(",") or "()" not in proto else 4) - 4))]
        shown = ["0xA"] + [lit(rng, v) for v in a] + extra
        if "()" in proto and rng.random() < .5:
            shown = shown[:4]
        text.append(f"    {callee}({', '.join(shown)});" if rng.random() < .93 else f"    y = {callee}({', '.join(shown)});")
    src = proto + "\n" + rng.choice(["", "static int unrelated(int);\n"]) + "\nvoid f(void *arg0, f32 arg1) {\n" + "\n".join(text) + "\n}\n"
    asm = asm_for(rng, calls, callee) if rng.random() < .9 else ""
    flags = rng.choice([["-G0", "-mips3", "-O2", "-mfp64"], ["-mgp32"], ["-mabi=32", "-O2"], ["-mgp64"], ["-mabi=eabi"], []])
    header = rng.choice(["", "", "", f"void {callee}(int);\n", "int other(void);\n"])
    return [src, "f" if rng.random() < .97 else "g", header, rng.choice(["mips"] * 12 + ["arm", None]), asm, flags]


FUNCTIONS = {"float_argument_prototype.variants": args}
