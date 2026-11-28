"""Generators for measured_callback_repairs (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "run", "f"]
OFFS = ["8", "0x8", "0x10", "", "20"]


def rows(rng, off1, off2):
    rec = rng.choice(["$s0", "$s0", "$a1", "$v0", "$s1"])
    cb = rng.choice(["$s2", "$v1"])
    base = rng.choice(["$s3", "$a2"])
    wrap = lambda o, r: f"{o}({r})"
    out = [[" ", "addiu $sp,$sp,-24", "addiu $sp,$sp,-24"],
           [" ", "jal func_80002000", "jal func_80002000"],
           [" ", "nop", "nop"],
           ["r", f"lw {rec},{wrap(off1, base)}", f"lw $a0,{wrap(off1, base)}"],
           ["r", f"beqz {rec},.L1", "beqz $a0,.L1"],
           [" ", "nop", "nop"],
           ["r", f"lw {cb},{wrap(off2, rec)}", f"lw {cb},{wrap(off2, '$a0')}"],
           [" ", f"beqz {cb},.L2", f"beqz {cb},.L2"],
           [" ", "nop", "nop"],
           [" ", f"jalr {cb}", f"jalr {cb}"],
           [" ", "nop", "nop"],
           [" ", "jr $ra", "jr $ra"]]
    if rng.random() < .3:
        out.insert(rng.randint(0, 2), [" ", "move $a1,$zero", "move $a1,$zero"])
    for _ in range(rng.choice([0, 0, 0, 1, 2])):
        r = rng.choice(out)
        k = rng.choice([0, 1, 2])
        r[k] = rng.choice([" ", "r", "nop", f"lw {rec},0({base})", "jalr $v0", "jal x"])
    if rng.random() < .1:
        out[1][1] = out[1][2] = "addiu $a0,$s0,1"
    if rng.random() < .05:
        out[3][1] = out[3][2] = "lw $s0,zz($s3)"
    return out


def source(rng, name, o1, o2):
    cb, rec = rng.choice(["cb", "callback"]), rng.choice(["rec", "obj"])
    dup = rng.choice(["", "", "", "", "", f"{cb}(0);"])
    s = f"void {name}(void *arg0) {{\n  void *{rec};\n  void (*{cb})(void *);\n  func_80002000();\n"
    s += f"  {rec} = M2C_FIELD(arg0, void **, {o1});\n  if ({rec} != NULL) {{\n    {cb} = M2C_FIELD({rec}, void (**)(void *), {o2});\n"
    s += f"    if ({cb} != NULL) {cb}({rec});\n  }}\n  {dup}\n}}\n"
    return s


def variants(rng):
    name = rng.choice(NAMES)
    off1, off2 = rng.choice(OFFS), rng.choice(OFFS)
    same = rng.random() < .85
    spell = lambda o: {"": "0", "8": rng.choice(["8", "0x8"]), "0x8": "8", "20": "0x14", "0x10": "16"}.get(o, o) if same else rng.choice(["1", "4"])
    src = source(rng, name, spell(off1), spell(off2))
    if rng.random() < .1:
        src = src.replace("NULL", "0")
    return [src, name, rows(rng, off1, off2)]


FUNCTIONS = {"measured_callback_repairs.variants": variants}
