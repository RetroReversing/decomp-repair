"""Generators for measured_event_frame_capture (tests/module_diff.py): 60-100 measured rows and a function with the m2c stores."""
from . import common

T = ["lw $v1, ($s0)", "move $s1, $a0", "addiu $v0, $zero, -1", "sw $v0, 60($s1)", "addiu $v0, $zero, 16000", "sw $v0, 72($s1)",
     "sw $v1, 68($s1)"]


def variants(rng):
    target = ["addiu $sp, $sp, -64"] + T + ["addiu $v0, $zero, 5", "sh $v0, 24($sp)", "addiu $a1, $sp, 24"]
    cand = ["addiu $sp, $sp, -48"] + T[:]
    if rng.random() < .1:
        target[rng.randrange(len(target))] = rng.choice(["nop", "addiu $sp, $sp, -32", "sw $v1, 0x44($s1)"])
    if rng.random() < .05:
        cand[0] = "addiu $sp, $sp, -64"
    if rng.random() < .08:
        target[3] = "addiu $v0, $zero, -0x1"
    if rng.random() < .1:
        target[1] = "move  $s1,   $a0"
    pad = [f"nop # {i}" for i in range(rng.choice([60, 70, 90, 100, 105, 30]))]
    t_rows = target + pad[:len(pad) // 2]
    c_rows = cand + pad[:len(pad) // 2]
    rows = [(" ", t, c) for t, c in zip(t_rows, c_rows)] + [("|", t, "") for t in t_rows[len(c_rows):]] + [("|", "", c) for c in c_rows[len(t_rows):]]
    if rng.random() < .05:
        rows.append((" ", "lui $a0, 0xZ", ""))
    dst, src, ev = rng.choice([("arg0", "arg1", "sp18"), ("a", "b", "ev"), ("x", "x", "e")])
    fm = lambda o, t, n: f"M2C_FIELD({o}, {t}, {n})"
    sep = rng.choice(["\n    ", " ", "\n"])
    stores = sep.join([f"{fm(dst, 's32 *', '0x3C')} = -1;", f"{fm(dst, 'u32 *', '0x44')} = (u32) {fm(src, 'u32 *', '0')};", f"{fm(dst, 's32 *', '0x48')} = 0x3E80;"])
    if rng.random() < .1:
        stores = stores.replace("0x3E80", rng.choice(["0x3e80", "0x3E81"]))
    body = f"    s16 {ev};\n    {ev} = 5;\n    {stores}\n    func_80000010(&{ev});"
    if rng.random() < .1:
        body += rng.choice(["\n    // x", "\n    volatile int q;", "\n" + common.c_text(rng, 3), f"\n    {ev} = 5;"])
    if rng.random() < .05:
        body = body.replace(f"s16 {ev};", "")
    sig = f"void func_80001234(void *{dst}, void *{src}) {{" if rng.random() < .93 else f"void func_80001234(s32 {dst}) {{"
    header = rng.choice(["", "", "", "int __repair_count;"])
    return [sig + "\n" + body + "\n}\n", "func_80001234" if rng.random() < .95 else "missing", header, [tuple(r) for r in rows]]


FUNCTIONS = {"measured_event_frame_capture.variants": variants}
