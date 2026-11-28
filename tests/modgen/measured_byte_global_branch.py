"""Generators for measured_byte_global_branch: the counter-increment draft and the target/candidate MIPS rows (10-20 of them)."""
NAMES = ["advance", "func_80001234"]


PERTURB = ["g", "limit", "test", "inc", "decl", "ret", "args", "note", "volatile", "wide", "suffix", "hex"]


def source(rng, name, p):
    g = "other" if p == "g" else "counter"
    limit = {"limit": "254", "suffix": "255U", "hex": "0xFFu"}.get(p, rng.choice(["0xFF", "255"]))
    test = {"test": "0xFEU", "hex": "255"}.get(p, rng.choice(["0xFFU", "0xFF", "255u"]))
    inc = {"inc": "6", "hex": "0x5"}.get(p, "5")
    decl = {"decl": "", "volatile": "extern volatile u8 counter;\n", "wide": "extern u16 counter;\n"}.get(p, f"extern u8 {g};\n")
    ret = "int" if p == "ret" else "void"
    args = "" if p == "args" else "void"
    note = "/* note */ " if p == "note" else ""
    body = f"    u8 result;\n    result = {limit};\n    if ((u8) {g} < {test}) {{\n        result = {g} + {inc};\n    }}\n    {note}{g} = result;\n"
    return f"{decl}{ret} {name}({args}) {{\n{body}}}\n"


TARGET = ['lui $v1, %hi(counter)', 'addiu $v1, $v1, %lo(counter)', 'lbu $v0, ($v1)', 'sltiu $v0, $v0, 0xff', 'beqz $v0, 0x20',
          'addiu $v0, $zero, 0xff', 'lbu $v0, ($v1)', 'addiu $v0, $v0, 5', 'jr $ra', 'sb $v0, ($v1)']
CANDIDATE = ['lui $v0, %hi(counter)', 'lbu $v0, %lo(counter)($v0)', 'lui $at, %hi(counter)', 'sb $v1, %lo(counter)($at)']


def rows(rng, p):
    target = list(TARGET)
    if p == "tnop":
        target[rng.randrange(len(target))] = "nop"
    if p == "tlimit":
        target[3] = "sltiu $v0, $v0, 0xfe"
    cand = list(CANDIDATE)
    if p == "cand":
        cand = cand[:-1]
    n = 9 if p == "short" else 21 if p == "long" else rng.choice([10, 10, 12])
    return [(rng.choice(["r", " ", "r"]), target[i] if i < len(target) else "", cand[i] if i < len(cand) else "") for i in range(n)]


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB + ["tnop", "tlimit", "cand", "short", "long"] + [None] * 10)
    return [source(rng, name if rng.random() < .97 else "other", p), name, "", rows(rng, p)]


FUNCTIONS = {"measured_byte_global_branch.variants": args}
