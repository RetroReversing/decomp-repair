"""Generators for measured_kmc_flag_update (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001234", "set_flag", "f"]
OBJS = ["obj", "p", "this"]
VALS = ["v", "temp_v0", "flags"]


def target_lines(rng, name, field):
    branch = rng.choice(["bne $v1, $v0", "bne $v1, $v0", "beqz $v0"])
    num = lambda n: rng.choice([str(n), hex(n)])
    five = rng.choice(["-5", "-5", "-0x5"])
    lines = [(f"{branch}, {num(rng.randint(1, 40))}", "nop"),
             (f"addiu $v1, $zero, {five}", "addiu $v0, $zero, -5"),
             (f"lw $v0, {field}($a0)", "lw $v0, 8($a0)"),
             (f"j {name}+{num(rng.randint(1, 60))}", "nop"),
             ("ori $v0, $v0, 4", "ori $v0, $v0, 4"),
             (f"lw $v0, {field}($a0)", "lw $v0, 8($a0)"),
             ("and $v0, $v0, $v1", "and $v0, $v0, $v1")]
    if rng.random() < .5:
        lines += [("jr $ra", "jr $ra"), (f"sw $v0, {field}($a0)", "sw $v0, 8($a0)")]
    else:
        lines += [(f"sw $v0, {field}($a0)", "sw $v0, 8($a0)"), ("jr $ra", "jr $ra"), ("nop", "nop")]
    return lines


def rows_for(rng, name, field):
    total = rng.choice([19, 22, 22, 19, 19, 20])
    body = target_lines(rng, name, field)
    if rng.random() < .1:
        body[rng.randrange(len(body))] = ("nop", "nop")
    rows = [[" ", l, r] for l, r in body]
    while len(rows) < total:
        pad = [rng.choice([" ", " ", "<"]), rng.choice(["nop", "move $a1, $a0", "addiu $sp, $sp, -0x18", "lw $v0, 4($a0)"]), rng.choice(["nop", "addiu $sp, $sp, -24"])]
        if rng.random() < .15:
            pad[1] = ""
        rows.insert(rng.choice([0, 0, len(rows)]), pad)
    # exactly four changed rows, one of them the addiu pair
    for row in rows:
        row[0] = " "
    idx = [i for i, row in enumerate(rows) if row[1] == "addiu $v1, $zero, -5" or row[1].startswith("addiu $v1, $zero, -")]
    changed = set(rng.sample(range(len(rows)), 4 if rng.random() < .9 else 3))
    if idx and rng.random() < .93:
        changed = set(list(changed)[:3]) | {idx[0]}
    for i in changed:
        rows[i][0] = rng.choice(["<", ">", "|"])
    return rows


def variants(rng):
    name = rng.choice(NAMES)
    field = rng.choice([8, 8, 8, 12, 0])
    obj, val = rng.choice(OBJS), rng.choice(VALS)
    f = rng.choice([str(field), str(field), hex(field), str(field + 4)])
    sp = rng.choice([" ", "", "\n    "])
    fld = f"M2C_FIELD({obj}, s32 *, {f})"
    body = [f"s32 {val};", f"if (c) {{{sp}{val} = {fld} | 4;{sp}}} else {{{sp}{val} = {fld} & ~4;{sp}}}{sp}{fld} = {val};"]
    if rng.random() < .1:
        body.append(f"{val} = 0;")
    if rng.random() < .1:
        body[0] = ""
    if rng.random() < .05:
        body.append(common.c_text(rng, 4))
    sig = rng.choice([f"void {name}(void *{obj})", f"void {name}(void *{obj})\n", f"void {name}(void *{obj}, int c)", f"s32 {name}(void *{obj})"])
    src = rng.choice(["", "", "void other(void) {}\n"]) + sig + " {\n    " + "\n    ".join(body) + "\n}\n"
    rows = rows_for(rng, name if rng.random() < .95 else "zzz", field)
    return [src, name if rng.random() < .95 else "missing", "", rows]


FUNCTIONS = {"measured_kmc_flag_update.variants": variants}
