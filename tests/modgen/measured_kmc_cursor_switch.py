"""Generators for measured_kmc_cursor_switch (tests/module_diff.py): diff rows `(tag, wanted, have)` built from the module's seven
assembly shapes (swap-then-call, two-byte cursor, switch mask, guarded call, early call, cursor advance order, label loop cursor)
with the matching m2c drafts, then perturbed so both the firing and the refusing branches occur."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate

NAMES = ["func_80001000", "f", "put", "sub_a", "g_run"]
IDS = ["obj", "input", "next", "saved", "value", "mask", "bit", "mode", "handle", "tmp"]
NUMS = ["0x10", "16", "8", "0x54", "12", "20u", "0xC", "4"]


def rows_of(lines, changes=(), extra=()):
    """`lines` as unchanged rows; `changes` maps a line index to its `have` text; `extra` are inserted (left empty) rows."""
    rows = []
    for i, line in enumerate(lines):
        if i in changes:
            rows.append(("r", line, changes[i]))
        else:
            rows.append((" ", line, line))
    for have in extra:
        rows.append(("r", "", have))
    return rows


def pick(rng, n, k):
    return rng.sample(range(n), min(n, k))


def swap_case(rng):
    name = rng.choice(NAMES)
    p, c = rng.sample(["72", "76", "0x48", "0x4C", "80", "12"], 2)
    p_asm, c_asm = (str(int(x, 0)) for x in (p, c))
    f = rng.choice(["func_80002000", "step", "poke"])
    asm = ["addiu $sp, $sp, -24", "sw $ra, 16($sp)", f"lw $v1, {p_asm}($a0)", "beqz $v1, 32", "move $a1, $a0", f"lw $v0, {c_asm}($a0)",
           f"sw $v1, {c_asm}($a0)", f"sw $v0, {p_asm}($a0)", f"jal {f}", f"lw $a0, {c_asm}($a1)", "lw $ra, 16($sp)", "jr $ra", "addiu $sp, $sp, 24"]
    idx = [i for i in range(len(asm)) if i != 4]
    ch = {i: "nop" for i in rng.sample(idx, 6)}
    rows = rows_of(asm, ch, extra=["move $a1, $a0"])
    o, s, n = rng.sample(IDS, 3)
    src = f"""s32 {f}(s32, void *);
void {name}(void *{o}) {{
    s32 {s};
    s32 {n};
    {n} = M2C_FIELD({o}, s32 *, {p});
    if ({n} != 0) {{
        {s} = M2C_FIELD({o}, s32 *, {c});
        M2C_FIELD({o}, s32 *, {c}) = {n};
        M2C_FIELD({o}, s32 *, {p}) = {s};
    }}
    {f}(M2C_FIELD({o}, s32 *, {c}), {o});
}}
"""
    return src, name, "", rows


def cursor_case(rng):
    name = rng.choice(NAMES)
    f = rng.choice(["func_80002000", "step", "poke"])
    field = rng.choice(["9", "10", "12", "0x11"])
    fa = str(int(field, 0))
    asm = ["addiu $sp, $sp, -32", "sw $s1, 20($sp)", "move $s1, $a0", "sw $s0, 16($sp)", "move $s0, $a1", "sw $ra, 24($sp)", "lbu $a0, ($s0)", f"jal {f}",
           "addiu $s0, $s0, 1", "move $v1, $v0", f"sb $v1, {fa}($s1)", "lbu $a0, ($s0)", "addiu $v0, $s0, 1", "addu $v1, $v1, $a0", f"sb $v1, {fa}($s1)",
           "lw $ra, 24($sp)", "lw $s1, 20($sp)", "lw $s0, 16($sp)", "jr $ra", "addiu $sp, $sp, 32"]
    ch = {8: ""}
    for i in rng.sample([0, 1, 2, 3, 4, 5, 6, 7, 9, 10, 12, 13], 4):
        ch[i] = "nop"
    rows = rows_of(asm, ch)
    o, i, v = rng.sample(IDS, 3)
    src = f"""s8 {f}(u8);
void *{name}(void *{o}, void *{i}) {{
    s8 {v};
    {v} = {f}(M2C_FIELD({i}, u8 *, 0));
    M2C_FIELD({o}, s8 *, {field}) = {v};
    M2C_FIELD({o}, s8 *, {field}) = (s8) ({v} + M2C_FIELD({i}, u8 *, 1));
    return {i} + 1 + 1;
}}
"""
    return src, name, "", rows


def switch_case(rng):
    name = rng.choice(NAMES)
    asm = ["addiu $v1, $zero, 1", "addiu $v0, $zero, 1", "beq $a2, $v0, 68", "sllv $v1, $v1, $a1", "slti $v0, $a2, 2", "beql $v0, $zero, 44",
           "addiu $v0, $zero, 2", "beql $a2, $zero, 60", "nor $v0, $zero, $v1", f"j {name}+72", "nop", "beql $a2, $v0, 72", "xor $a0, $a0, $v1",
           f"j {name}+72", "nop", f"j {name}+72", "and $a0, $a0, $v0", "or $a0, $a0, $v1", "jr $ra", "move $v0, $a0"]
    ch = {0: "", 3: "sllv $v1, $v0, $a1"}
    for i in rng.sample([1, 2, 4, 5, 6, 7, 8, 12], 6):
        ch[i] = "nop"
    rows = rows_of(asm, ch, extra=["nop"])
    a, b, c, d, e = rng.sample(IDS, 5)
    src = f"""s32 {name}(s32 {a}, s32 {b}, s32 {c}) {{
    s32 {d};
    s32 {e};
    {e} = {a};
    {d} = 1 << {b};
    switch ({c}) {{
    case 0: {e} &= ~{d}; break;
    case 2: {e} ^= {d}; break;
    case 1: {e} |= {d}; break;
    }}
    return {e};
}}
"""
    return src, name, "", rows


def else_case(rng):
    name = rng.choice(NAMES)
    flag, prep, other, fin, table, call = rng.sample(["D_80001000", "func_a", "func_b", "func_c", "tbl", "func_d", "flagx"], 6)
    first, second = rng.choice(["8", "12", "16"]), rng.choice(["20", "24"])
    prefix = ["addiu $sp, $sp, -24", "sw $ra, 20($sp)", "sw $s0, 16($sp)", "or $s0, $a0, $zero"] + ["nop"] * 8
    asm = prefix + [f"lui $v0, %hi({flag})", f"lbu $v0, %lo({flag})($v0)", "bnez $v0, 108", "addiu $a0, $zero, 1", f"jal {prep}", f"addiu $a1, $s0, {first}",
                    f"addiu $a0, $s0, {second}", f"jal {other}", "move $s0, $v0", f"lui $a1, %hi({table})", f"addiu $a1, $a1, %lo({table})", f"jal {fin}",
                    "move $a0, $s0", f"j {name}+116", "nop", f"jal {call}", "nop", "lw $ra, 20($sp)", "lw $s0, 16($sp)", "jr $ra", "addiu $sp, $sp, 24"]
    at = len(prefix) + 16
    rows = rows_of(asm, {at: "addiu $a0, $zero, 1"})
    inp, handle = rng.sample(IDS, 2)
    src = f"""s32 {call}(s32);
void {name}(void *{inp}) {{
    s32 {handle};
    if ({flag} == 0) {{
        {handle} = {prep}(1, {inp} + {first});
        {other}({inp} + {second});
        {fin}({handle}, &{table});
        return;
    }}
    {call}(1);
}}
"""
    return src, name, "", rows


def early_case(rng):
    name = rng.choice(NAMES)
    call = rng.choice(["func_80002000", "step"])
    code, field, guard, nxt = rng.choice(["7", "12", "33"]), rng.choice(["20", "12", "0x30"]), rng.choice(["3", "5"]), rng.choice(["40", "88"])
    g = rng.choice(["D_80001000", "gstate"])
    fa = str(int(field, 0))
    chunk = [f"beqz $v0, {nxt}", f"addiu $a0, $zero, {code}", f"lui $v0, %hi({g})", f"lw $v0, %lo({g})($v0)", f"lhu $v1, {fa}($v0)", f"addiu $v0, $zero, {guard}",
             f"beq $v1, $v0, {nxt}", f"addiu $a0, $zero, {code}", f"jal {call}", "nop", f"j {name}+{rng.choice(['120', '300'])}", "nop"]
    pre = [rng.choice(["lw $a0, 0($s0)", "addu $v0, $v0, $v1", "sw $zero, 4($sp)", "nop"]) for _ in range(rng.choice([18, 19, 30, 40]))]
    asm = pre + chunk
    rows = rows_of(asm, {len(pre) + 9: f"addiu $a0, $zero, {code}"})
    x, y, z = rng.sample(IDS, 3)
    src = f"""void {call}(s32);
void {name}(void) {{
    s32 {x};
    void *{y};
    if ((({x} != 0) || ({y} != 0) || ({z} != 0)) && (M2C_FIELD(M2C_FIELD(&{g}, void **, 4), u16 *, {field}) != {guard})) {{
        {call}({code});
        return;
    }}
}}
"""
    return src, name, "", rows


def advance_case(rng):
    name = rng.choice(NAMES)
    amount = rng.choice(["16", "0x10", "8"])
    a1, a2, a3 = rng.sample(["$a0", "$a1", "$a2", "$t0", "$t1"], 3)
    mid = f"addiu {a2}, {a2}, {amount}"
    rows = [(" ", "nop", "nop"), ("r", f"addiu {a1}, {a1}, {amount}", f"addiu {a3}, {a3}, {amount}"), (" ", mid, mid),
            ("r", f"addiu {a3}, {a3}, {rng.choice([amount, amount, '16'])}", f"addiu {a1}, {a1}, {amount}"), (" ", "jr $ra", "jr $ra")]
    p1, sc, p2 = rng.sample(["p", "q", "n", "acc", "r"], 3)
    ind = rng.choice(["    ", "\t"])
    sdecl = rng.choice(["u8 *", "s32 ", "u32 "])
    src = f"""void {name}(void) {{
{ind}s32 *{p1};
{ind}s32 *{p2};
{ind}{sdecl}{sc};
{ind}{p1} = (s32 *) (((u8 *) {p1}) + {rng.choice(['16', '0x10'])});
{ind}{sc} += {amount};
{ind}{p2} = (s32 *) (((u8 *) {p2}) + {amount});
}}
"""
    return src, name, "", rows


def label_case(rng):
    name = rng.choice(NAMES)
    cur, base, label, label2 = rng.sample(["cursor", "ptr", "base", "again", "loop1", "loop2", "p"], 4)
    stride = rng.choice(["4", "8"])
    w, h = rng.sample(["$s0", "$s1", "$s2", "$s3", "$v0"], 2)
    rows = [("r", f"move {w}, $a0", f"move {h}, $a0"), ("r", f"addiu {w}, {w}, {stride}", f"addiu {h}, {h}, {stride}"), (" ", "nop", "nop")]
    for _ in range(rng.randint(1, 3)):
        rows.append(("r", rng.choice(["lw $v0, 0($a0)", "nop", "sw $v0, 4($a0)"]), rng.choice(["lw $v1, 0($a0)", "or $v0, $v0, $zero"])))
    rng.shuffle(rows)
    ind = "    "
    src = f"""void {name}(void *{base}) {{
    void *{cur};
    s32 i;
{ind}{cur} = {base};
{label}:
    *(s32 *){cur} = 0;
    {cur} += {stride};
    if (i != 0) goto {label};
{ind}{cur} = {base};
{label2}:
    *(s32 *){cur} = 1;
    {cur} += {stride};
    if (i != 1) goto {label2};
}}
"""
    return src, name, "", rows


CASES = [swap_case, cursor_case, switch_case, else_case, early_case, advance_case, label_case]
EDITS = [("s32", "s16"), ("M2C_FIELD", "FIELD"), ("nop", "sll $zero, $zero, 0"), ("return", "return 0"), ("(s8)", "(u8)"), (" != 0", " == 0"), ("void", "int"),
         ("    s32", "    u32"), ("+= ", "+= 1 + "), ("goto", "goto2"), ("0x10", "0x20"), ("= 1;", "= 2;")]
ASM_EDITS = [("addiu $a0", "addiu $a1"), ("jal ", "jalr "), ("$zero", "$v0"), ("nop", "break"), ("0x", "0X")]


def args(rng):
    src, name, header, rows = rng.choice(CASES)(rng)
    src = mutate(rng, src, EDITS, rounds=(0, 0, 0, 0, 1, 2))
    if rng.random() < .12:
        header = rng.choice([f"void {name}(void);", "extern int x;", f"int {name}x;"])
    rows = [tuple(r) for r in rows]
    if rng.random() < .35 and rows:
        i = rng.randrange(len(rows))
        t, a, b = rows[i]
        a2, _ = mutate(rng, a, ASM_EDITS, rounds=(1,)), 0
        rows[i] = (t, a2, b)
    if rng.random() < .1 and rows:
        rows.pop(rng.randrange(len(rows)))
    if rng.random() < .08:
        rows.insert(rng.randrange(len(rows) + 1), (" ", "nop", "nop"))
    if rng.random() < .05:
        rows = rows[:rng.randrange(len(rows) + 1)]
    return [src, name if rng.random() < .96 else "other", header, rows]


FUNCTIONS = {"measured_kmc_cursor_switch.variants": args}
