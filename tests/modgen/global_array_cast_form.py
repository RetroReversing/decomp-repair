"""Generators for global_array_cast_form (tests/module_diff.py): small extern scalars and pointers a function only reads
(plain, `G->f`, `G[i]`), with assembly that splits the global's high half or not."""

TYPES = ["s32", "u32", "s16", "u8", "int", "Obj *", "struct Obj *", "void *", "u8 *", "unsigned char", "char", "f64", "s32 *"]
FLAGS = [["-G8", "-mips2", "-O2"], ["-G", "8", "-O2"], ["-G4"], ["-G0"], ["-O2"], "-G8 -mips3", ["-G2"], ["-G16"], []]
SYMS = ["D_800B9ECC", "D_8000949C", "gObj", "sVal", "G"]
READS = ["  x = {s}->f;", "  y = {s}[2];", "  x = {s} + 1;", "  call({s});", "  x = {s}->f + {s}->g;", "  z = {s};", "  {s} = 0;",
         "  p = &{s};", "  x = {s}.f;", "  {s}++;", "  x = {s}[i]->f;", "  if ({s}) {{ y = 1; }}", "  x = ({s}) * 2;", "  x = &{s}->f;"]


def asm_for(rng, s):
    lines = []
    shape = rng.random()
    if shape < .35:  # a lui held away from its load (split high)
        lines += [f"lui $v0, %hi({s})", "addiu $a0, $a0, 1", f"lw $v1, %lo({s})($v0)"]
    elif shape < .5:
        lines += [f"lui $v0, %hi({s})", f"lw $v0, %lo({s})($v0)"]  # one macro-like pair
    elif shape < .6:
        lines += [f"lui $at, %hi({s})", f"lw $v0, %lo({s})($at)"]
    elif shape < .7:
        lines += [f"lui $v1, %hi({s})", f"lw $v0, %lo({s})($v1)", f"lw $a0, %lo({s}+4)($v1)"]
    elif shape < .78:
        lines += [f"lui $v1, %hi({s})", f"sw $v0, %lo({s})($v1)"]
    elif shape < .85:
        lines += [f"lui $v1, %hi({s})", f"addiu $v1, $v1, %lo({s})"]
    elif shape < .92:
        lines += [f"lui $v1, %hi({s})", f"lwc1 $f0, %lo({s})($v1)"]
    else:
        lines += [f"lw $v0, %gp_rel({s})($gp)"]
    if rng.random() < .2:
        lines.insert(rng.randrange(len(lines) + 1), "/* 12 800 */ nop")
    return lines


def firing(rng):
    """One pointer or integer global, read only, with a held-away `lui`: the proposal's own shape."""
    s = rng.choice(SYMS)
    ty = rng.choice(["Obj *", "struct Obj *", "s32", "u8", "s32 *", "Obj *", "u32"])
    reads = [rng.choice(["  x = {s}->f;", "  y = {s}[2];", "  x = {s} + 1;", "  x = {s}->f + {s}->g;"] if ty.endswith("*") else ["  x = {s} + 1;", "  call({s});"]).format(s=s)
             for _ in range(rng.randint(1, 3))]
    asm = [f"lui $v0, %hi({s})", "addiu $a0, $a0, 1", f"lw $v1, %lo({s})($v0)"] if rng.random() < .7 else asm_for(rng, s)
    src = f"extern {ty} {s};\ns32 fn(s32 a) {{\n  s32 x;\n  s32 y;\n" + "\n".join(reads) + "\n  return 0;\n}\n"
    return [src, "fn", "", "\n".join(asm), rng.choice(FLAGS[:4] + FLAGS[5:6])]


def args(rng):
    if rng.random() < .5:
        return firing(rng)
    syms = rng.sample(SYMS, rng.randint(1, 3))
    decls, body, asm = [], [], []
    for s in syms:
        ty = rng.choice(TYPES)
        if rng.random() < .95:
            decls.append(rng.choice([f"extern {ty} {s};"] * 6 + [f"  extern {ty}   {s} ;", f"{ty} {s};"]))
        for _ in range(rng.randint(1, 3)):
            body.append(rng.choice(READS[:4] * 2 + READS).format(s=s))
        asm += asm_for(rng, s)
    src = "\n".join(decls) + "\ns32 fn(s32 a) {\n  s32 x;\n  s32 y;\n" + "\n".join(body) + "\n  return 0;\n}\n"
    if rng.random() < .15:
        src += "void other(void) {\n  x = " + rng.choice(syms) + ";\n}\n"
    header = ""
    if rng.random() < .1:
        header = "\n".join(d for d in decls if rng.random() < .8)
    return [src, rng.choice(["fn"] * 20 + ["other"]), header, "\n".join(asm) if rng.random() < .96 else "", rng.choice(FLAGS)]


def split_args(rng):
    s = rng.choice(SYMS)
    return [s, "\n".join(asm_for(rng, s) + (asm_for(rng, "G") if rng.random() < .3 else []))]


FUNCTIONS = {"global_array_cast_form.variants": args, "global_array_cast_form.split_high": split_args}
