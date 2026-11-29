"""Generators for targeted_switch_labels (tests/module_diff.py): switches with explicit cases and linked jump-table difference rows.
A row travels as [table, target, candidate, case]; the wrappers turn them into the dicts the Python reads."""
import importlib

NAMES = ["func_80001234", "foo"]


def _rows(rows):
    return [{"table": t, "target": a, "candidate": b, "case": c} for t, a, b, c in rows]


def _mod():
    return importlib.import_module("decomprepair.targeted_switch_labels")


WRAPPERS = {
    "targeted_switch_labels.variants": lambda s, n, r: _mod().variants(s, n, _rows(r)),
    "targeted_switch_labels.empty_arm_variants": lambda s, n, r: _mod().empty_arm_variants(s, n, _rows(r)),
    "targeted_switch_labels.default_swap_variants": lambda s, n, r: _mod().default_swap_variants(s, n, _rows(r)),
}


def fmt_case(rng, k, hexed):
    return f"case 0x{k:x}:" if hexed else f"case {k}:"


def switch_source(rng, name, cases, groups=None, default=True, nested=False, asm=False):
    hexed = rng.random() < .3
    arms = []
    cs = list(cases)
    i = 0
    while i < len(cs):
        n = rng.choice([1, 1, 1, 2]) if groups is None else groups
        labels = " ".join(fmt_case(rng, k, hexed) for k in cs[i:i + n])
        arms.append(f"    {labels}\n        f({cs[i]});\n        break;")
        i += n
    if default:
        arms.append(rng.choice(["    default:\n        g();\n        break;", "    default:\n        return;"]))
    body = "\n".join(arms)
    inner = f"    if (a) {{\n    switch (b) {{\n    case 1:\n    case 2:\n        h();\n        break;\n    }}\n    }}\n" if nested else ""
    extra = "    asm(\"nop\");\n" if asm else ""
    return f"void {name}(s32 a, s32 k) {{\n{extra}{inner}    switch (k) {{\n{body}\n    }}\n}}\n"


def relabel_args(rng):
    name = rng.choice(NAMES)
    cases = sorted(rng.sample(range(0, 14), rng.randint(3, 8)))
    pick = rng.sample(cases, rng.randint(2, min(4, len(cases))))
    if rng.random() < .05:
        pick = pick + [pick[0]]
    addrs = [f"L{k}" for k in range(len(pick))]
    rot = addrs[1:] + addrs[:1]
    rows = [["tbl" if rng.random() < .97 else "tbl2", t, c, k] for k, c, t in zip(pick, addrs, rot)]
    if rng.random() < .15:
        rows[-1][1] = rows[0][1]
    src = switch_source(rng, name, cases, groups=rng.choice([1, 1, 2]), default=rng.random() < .6, nested=rng.random() < .1, asm=rng.random() < .05)
    return [src, name if rng.random() < .96 else "other", rows]


def empty_args(rng):
    name = rng.choice(NAMES)
    cases = sorted(rng.sample(range(2, 14), rng.randint(2, 7)))
    moved = rng.sample(range(0, 16), rng.randint(1, 3))
    rows = [["tbl", "TGT", f"C{k}", k] for k in moved]
    if rng.random() < .1:
        rows[0][2] = "TGT"
    src = switch_source(rng, name, cases, groups=rng.choice([1, 2, 2]), default=rng.random() < .75)
    return [src, name, rows]


def swap_args(rng):
    name = rng.choice(NAMES)
    cases = sorted(rng.sample(range(2, 14), rng.randint(2, 7)))
    a, b = rng.sample(range(0, 16), 2)
    rows = [["tbl", "Y", "X", a], ["tbl", "X", "Y", b]]
    if rng.random() < .1:
        rows[1][0] = "tbl2"
    src = switch_source(rng, name, cases, groups=rng.choice([1, 1, 2]), default=rng.random() < .8)
    return [src, name, rows]


ASM = """/* 0 */ lui $v0, %hi(sel)
/* 4 */ lw $v0, %lo(sel)($v0)
/* 8 */ addiu $sp, $sp, -24
/* c */ addiu $v1, $v0, -1
/* 10 */ sltiu $a0, $v1, {n}
/* 14 */ beqz $a0, .L80001040
/* 18 */ sw $ra, 20($sp)
/* 1c */ sll $v1, $v1, 2
/* 20 */ lui $at, %hi(jtbl)
/* 24 */ addu $at, $at, $v1
/* 28 */ lw $v0, %lo(jtbl)($at)
/* 2c */ jr $v0
/* 30 */ nop
"""


def zero_args(rng):
    name = rng.choice(NAMES)
    n = rng.choice([3, 4, 5, "0x6", 7, 4])
    nn = int(str(n), 0) if isinstance(n, str) or True else n
    asm = ASM.replace("%hi(jtbl)", "%hi(jtbl)").format(n=n)
    # the table base register must be a single register (the module's pattern): rename $at to $a1 for the match
    asm = asm.replace("$at", "$a1")
    if rng.random() < .08:
        asm = asm.replace("sel", "other", 1)
    if rng.random() < .05:
        asm = asm.replace("sltiu", "sltu")
    cases = list(range(1, nn + 1)) if rng.random() < .93 else list(range(2, nn + 1))
    arms = "\n".join(f"    case {k}:\n        f({k});\n        break;" for k in cases)
    default = rng.choice([""] * 9 + ["    default:\n        break;"])
    zero = rng.choice(["    case 0:\n        break;\n"] * 8 + ["    case 0x0:\n        break;\n", ""])
    decl = rng.choice(["", "", "    s32 t;\n"])
    param = rng.choice(["volatile u32 mode, s32 b"] * 8 + ["volatile unsigned int mode, s32 b", "u32 mode, s32 b", "volatile u32 mode"])
    src = f"void {name}({param}) {{\n{decl}    switch (sel) {{\n{zero}{arms}\n{default}\n    }}\n}}\n"
    return [src, name if rng.random() < .96 else "other", asm]


FUNCTIONS = {
    "targeted_switch_labels.variants": lambda rng: rng.choice([relabel_args, empty_args, swap_args])(rng),
    "targeted_switch_labels.empty_arm_variants": empty_args,
    "targeted_switch_labels.default_swap_variants": swap_args,
    "targeted_switch_labels.zero_bound_variants": zero_args,
}
