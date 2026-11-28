"""Generators for measured_kmc_event_timestamp (tests/module_diff.py), built from tests/test_measured_kmc_event_timestamp.py."""
from . import common

TIME = ('M2C_FIELD(event, s32 *, 4) = (s32) (M2C_FIELD(clock, s32 *, 0x1C) + '
        'M2C_FIELD(M2C_FIELD(voice, void **, 8), s32 *, 0xD8));')
NEXT = 'M2C_FIELD(event, s32 *, 0) = 0;'
FLOAT = 'M2C_FIELD(event, f32 *, 0xC) = value;'
INT = 'M2C_FIELD(event, s32 *, 0xC) = (s32) (value & 0xFF);'


def variants(rng):
    floating = rng.random() < .5
    code = rng.choice([7, 7, 7, 8, 12])
    kind = "f32" if floating else "s32"
    typ = f"M2C_FIELD(event, s16 *, 8) = {rng.choice([str(code), str(code), '0x' + format(code, 'X')])};"
    time = TIME
    nxt = NEXT
    payload = FLOAT if floating else INT
    order = [typ, nxt, time, payload] if floating else [payload, time, typ, nxt]
    if rng.random() < .1:
        order = list(reversed(order))
    if rng.random() < .08:
        time = time.replace("0xD8", "0xDC")
        order[order.index(TIME)] = time if TIME in order else order[0]
    if rng.random() < .08:
        order.insert(rng.randint(0, 3), rng.choice(["/* keep */", "x();", "// c"]))
    params = f"void *clock, void *voice, {kind} value"
    if rng.random() < .1:
        params = params.replace("clock", "event" if rng.random() < .5 else "clk")
    decl = rng.choice(["void *event;", "void *event;", "volatile void *event;", "s32 __repair_time;\n    void *event;"])
    source = (f'void example({params}) {{\n    {decl}\n    event = allocate();\n    if (event) {{\n        '
              + rng.choice(["\n        ", "\n        ", " ", "\n\t"]).join(order) + '\n    }\n}\n')
    target = ['lw $v0, 8($s0)', 'lw $v1, 0x1c($s1)', 'lw $a0, 0xd8($v0)', f'addiu $v0, $zero, {code}', 'sh $v0, 8($a2)']
    target += ['swc1 $f20, 0xc($a2)'] if floating else ['andi $v0, $s2, 0xff', 'sw $v0, 0xc($a2)']
    target += ['sw $zero, ($a2)', 'addu $v1, $v1, $a0', 'sw $v1, 4($a2)']
    if rng.random() < .1:
        target[rng.randrange(len(target))] = rng.choice(["nop", "lw  $v0,  0x8($s0)"])
    candidate = ['jal allocate', 'nop', rng.choice(['sh $v0, 8($a2)', 'sh $v0, 8($a2)', 'nop', 'sw $v0, 0xc($a2)'])]
    if rng.random() < .1:
        candidate = ['nop'] + candidate
    if rng.random() < .1:
        candidate = []
    n = rng.choice([30, 30, 30, 45, 46, 29, 35])
    rows = [[rng.choice(["x", "", "y"]), target[i] if i < len(target) else rng.choice(["nop", "", "addiu $a0, $a0, 0x10"]),
             candidate[i] if i < len(candidate) else rng.choice(["nop", ""])] for i in range(n)]
    if rng.random() < .05:
        source += common.c_text(rng, 3)
    name = "example" if rng.random() < .95 else "missing"
    return [source, name, "", rows]


FUNCTIONS = {"measured_kmc_event_timestamp.variants": variants}
