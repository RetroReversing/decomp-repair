"""Generators for measured_kmc_lifetimes (tests/module_diff.py): the four traces and sources of tests/test_measured_kmc_lifetimes.py
(narrow call result, guarded pointer walk, paired counters, slot records) with mutations."""
from .common import mutate

CALL_TRACE = """jal reserve
addiu $a1, $zero, 2
lw $v1, 16($s0)
andi $v0, $v0, 0xffff
sll $a0, $v0, 2
addu $v1, $v1, $a0
sw $zero, ($v1)
lw $t0, ($s1)
sll $a0, $v0, 3
addu $t0, $t0, $a0
sw $a2, ($t0)
lw $v1, 4($s1)
sw $a1, ($v1)
lw $ra, 16($sp)
lw $s0, 20($sp)
jr $ra
addiu $sp, $sp, 24"""
CALL_SRC = """
s32 reserve();
void emit(void *ctx) {
    s32 ticket;
    ticket = reserve(ctx, 2) & 65535;
    write_ticket(ctx, ticket);
}
"""
CALL_EDITS = [("s32 reserve();", ""), ("& 65535", "& 0xFFFF"), ("& 65535", "& 255"), ("write_ticket", "ticket <<= 1; write_ticket"), ("write_ticket", "ticket++; write_ticket"), ("s32 ticket;", "u16 ticket;"),
              ("void emit(", "s32 emit("), ("emit(void *ctx) {", "emit(void *ctx) {\n    if (ctx) { return; }"), ("    ticket =", "    { ticket ="), ("reserve(ctx, 2)", "other(ctx, 2)"),
              ("void emit", "void emit2(void);\nvoid emit"), ("ticket = ", "ticket = 1; ticket = "), ("write_ticket(ctx, ticket)", "write_ticket(ctx, ticket++)"), ("s32 ticket;", "s32 ticket, other;"),
              ("reserve(ctx, 2)", "reserve(ctx, g())"), ("s32 reserve();", "s32 reserve(void);")]
CALL_TRACE_EDITS = [("andi $v0, $v0, 0xffff", "andi $v0, $v0, 65535"), ("andi $v0, $v0, 0xffff", "andi $v0, $v0, 0xff"), ("sll $a0, $v0, 2", "sll $a0, $v0, 3"), ("jal reserve", "jal other"),
                    ("lw $ra, 16($sp)", "lw $ra, 20($sp)"), ("addiu $sp, $sp, 24", "nop"), ("lw $s0, 20($sp)\n", "lw $s0, 20($sp)\nlw $s1, 24($sp)\n"), ("sw $zero, ($v1)", "move $v0, $a0")]
CALL_HEADERS = ["", "", "", "extern void emit(void *);", "void emit(void *ctx);"]

WALK_TRACE = """lh $v0, 2($s2)
blez $v0, 64
move $s1, $zero
move $s0, $s2
lw $v0, 24($s0)
addu $a0, $v0, $s3
beqz $a0, 44
sw $a0, 24($s0)
move $a1, $s3
jal fix_row
move $a2, $s4
lh $v0, 2($s2)
addiu $s1, $s1, 1
slt $v0, $s1, $v0
bnez $v0, 16
addiu $s0, $s0, 8
lw $ra, 24($sp)"""
WALK_SRC = """
void relocate(void *base, s32 delta, s32 extra) {
    void *cursor;
    s32 count, address;
    count = 0;
    if (M2C_FIELD(base, s16 *, 2) > 0) {
        cursor = base;
        again: {
            address = M2C_FIELD(cursor, s32 *, 24) + delta;
            M2C_FIELD(cursor, s32 *, 24) = address;
            if (address != 0) {
                fix_row(address, delta, extra);
            }
            count += 1;
            cursor += 8;
        }
        if (count < M2C_FIELD(base, s16 *, 2)) goto again;
    }
}
"""
WALK_EDITS = [("cursor += 8;", "cursor += 4;"), ("count = 0;", "goto again; count = 0;"), ("count = 0;", "count = 0; zero = 0;"), ("> 0)", "> zero)"), ("fix_row", "relocate"), ("fix_row", "other"),
              ("again", "loop"), ("s16 *, 2", "s16 *, 0x2"), ("24)", "0x18)"), ("s32 delta, s32 extra", "s32 delta, M2C_UNK extra"), ("void *base, s32 delta, s32 extra", "void *base, s32 extra, s32 delta"),
              ("count += 1;", "count += 2;"), ("again: {", "again: /* c */ {"), ("address != 0", "address == 0"), ("delta, extra", "extra, delta"), ("void *cursor;", "void *cursor; s32 zero;"),
              ("if (count <", "if (cursor <")]
WALK_TRACE_EDITS = [("bnez $v0, 16", "bnez $v0, 20"), ("blez $v0, 64", "blez $v0, 60"), ("beqz $a0, 44", "beqz $a0, 40"), ("lh $v0, 2($s2)\nblez", "lh $v0, ($s2)\nblez"), ("24($s0)", "28($s0)"),
                    ("fix_row", "other"), ("$s0, 8", "$s0, 4"), ("move $a2, $s4", "move $a2, $s5")]

COUNTER_TRACE = """move $t0, $a0
lw $v0, 84($t0)
lw $v1, 96($t0)
lw $a2, 376($v1)
lw $a3, 372($v1)
addu $a3, $a3, $v1
subu $a3, $a3, $v0
addu $a2, $a2, $v1
subu $a2, $a2, $v0
sb $v0, 5($a1)
nop
lw $v0, 96($t0)
sw $a2, 376($v0)
lw $v0, 96($t0)
jr $ra
sw $a3, 372($v0)"""
COUNTER_SRC = """
void update(void *owner, void *out) {
    s32 total; s32 right; s32 left; s32 p; s32 q; s32 next_right; s32 next_left;
    void *input; void *state;
    input = M2C_FIELD(owner, void **, 0x54);
    state = M2C_FIELD(owner, void **, 0x60);
    right = M2C_FIELD(state, s32 *, 0x178);
    left = M2C_FIELD(state, s32 *, 0x174);
    total = M2C_FIELD(input, s32 *, 0x10) + M2C_FIELD(input, s32 *, 0x14);
    if (total >= 0x5DD) {
        next_left = left + (left < 0xFA);
        p = M2C_FIELD(out, u8 *, 4) - next_left;
        M2C_FIELD(out, u8 *, 4) = (u8) (p & ((s32) ~p >> 0x1F));
    } else {
        next_left = left - (left >= 6);
    }
    if (total < -0x5DC) {
        next_right = right + (right < 0xFA);
        q = M2C_FIELD(out, u8 *, 5) - next_right;
        M2C_FIELD(out, u8 *, 5) = (u8) (q & ((s32) ~q >> 0x1F));
    } else {
        next_right = right - (right >= 6);
    }
    M2C_FIELD(M2C_FIELD(owner, void **, 0x60), s32 *, 0x178) = next_right;
    M2C_FIELD(M2C_FIELD(owner, void **, 0x60), s32 *, 0x174) = next_left;
}
"""
COUNTER_EDITS = [("0x178) = next_right", "0x178) = right"), ("void *input;", "void *input; volatile s32 v;"), ("owner", "obj"), ("next_left", "right"), ("left < 0xFA", "left < 250"), ("void update(void *owner, void *out)", "void update(void *out, void *owner)"),
                 ("s32 total;", "s32 total, extra;"), ("void update", "void update2(void);\nvoid update"), ("s32 q;", "s32 q; s32 next_left2;"), ("0x5DD", "1501"), ("0x1F", "31"), ("next_right = right + (right < 0xFA);", "next_right = right + (right < 0xFA) + 1;"),
                 ("    void *input; void *state;", "    void *input; void *state; s32 next_right2;"), ("void update(void *owner, void *out)", "s32 update(void *owner, void *out)")]
COUNTER_TRACE_EDITS = [("addu $a3, $a3, $v1", "addu $a3, $a3, $v0"), ("jr $ra\nsw $a3, 372($v0)", "jr $ra\nsw $a3, 368($v0)"), ("sw $a2, 376($v0)", "sw $a2, 380($v0)"), ("addu $a2, $a2, $v1", "nop")]

SLOT_TRACE = """xori $v0, $a1, 6
sltu $v0, $zero, $v0
negu $v0, $v0
and $a1, $a1, $v0
sltiu $v0, $a1, 4
lhu $v1, 14($a2)
lhu $v0, 18($a2)
lw $v1, 24($a0)
sll $v0, $a1, 1
lhu $a2, 14($v1)
lhu $v0, 18($v1)
sll $v0, $a1, 1
lhu $v1, 14($v0)
lw $v0, 24($a0)
sll $v0, $a1, 1
lw $v1, 32($a0)
addu $v0, $v0, $a1
sll $v0, $v0, 2
lui $at, %hi(table_a)
addu $at, $at, $v0
sw $v1, %lo(table_a)($at)
lw $v1, 36($a0)
lui $at, %hi(table_b)
addu $at, $at, $v0
sw $v1, %lo(table_b)($at)
lw $v1, 40($a0)
lui $at, %hi(table_c)
addu $at, $at, $v0
sw $v1, %lo(table_c)($at)
jr $ra
nop"""
_mode = 'M2C_FIELD(M2C_FIELD(&shared, void **, 128), u16 *, 14)'
_flags = 'M2C_FIELD(M2C_FIELD(&shared, void **, 128), u16 *, 18)'
_kind = 'M2C_FIELD(record, s32 *, 24)'
_scale = 'slot = masked * 2'
SLOT_SRC = f"""
void route(void *record) {{
    s32 slot; s32 offset; u16 mode; u32 masked;
    slot = *M2C_FIELD(M2C_FIELD(&owner, void **, 64), s32 **, 4);
    masked = slot & -(slot != 6);
    if ((masked < 4U) && ((({_mode} == 2) && !({_flags} & 1) && ({_scale}, ({_kind} == 3))) ||
        ((mode = {_mode}, (mode == {_kind})) && ({_flags} & 1) && ({_scale}, (mode == 2))) ||
        ((mode = {_mode}, (mode == 1)) && ({_scale}, ({_kind} == mode))))) {{
        offset = (slot + masked) * 4;
        *(&table_a + offset) = M2C_FIELD(record, s32 *, 32);
        *(&table_b + offset) = M2C_FIELD(record, s32 *, 36);
        *(&table_c + offset) = M2C_FIELD(record, s32 *, 40);
    }}
}}
"""
SLOT_EDITS = [("table_c", "table_d"), ("*, 24)", "*, 25)"), ("*, 32)", "*, 0x20)"), ("u16 mode;", "u16 mode; s32 x;"), ("record", "rec"), ("offset = (slot + masked) * 4;", "offset = (slot + masked) * 8;"),
              ("masked < 4U", "masked < 5U"), ("void route(void *record)", "void route(void *record, s32 x)"), ("*, 64)", "*, 0x40)"), ("&shared", "&other"), ("slot = masked * 2", "slot = masked * 3"),
              ("masked = slot &", "masked = slot |"), ("    }\n}", "    }\n    tail();\n}"), ("*(&table_b + offset)", "*(&table_b + offset + 1)"), ("table_b", "table_a"), ("void route", "void route2(void);\nvoid route")]
SLOT_TRACE_EDITS = [("14($a2)", "16($a2)"), ("lw $v1, 24($a0)", "lw $v1, 28($a0)"), ("sll $v0, $a1, 1\nlhu $a2", "nop\nlhu $a2"), ("table_b", "table_z"), ("lw $v1, 36($a0)", "lw $v1, 37($a0)"),
                    ("sltiu $v0, $a1, 4", "sltiu $v0, $a1, 5"), ("jr $ra\nnop", "jr $ra")]


def rows_of(rng, trace, change=3):
    lines = trace.strip().splitlines()
    pick = change if rng.random() < .85 else rng.randrange(len(lines))
    out = [('r' if i == pick else ' ', line, 'different register' if i == pick else line) for i, line in enumerate(lines)]
    r = rng.random()
    if r < .05:
        out = [(' ', a, b) for _, a, b in out]
    elif r < .1:
        out = out[:rng.randint(0, 20)]
    elif r < .15:
        out = out + [(' ', 'nop', 'nop')] * 120
    return out


def args(rng):
    k = rng.random()
    header = rng.choice(CALL_HEADERS) if rng.random() < .5 else ""
    if k < .25:
        trace = mutate(rng, CALL_TRACE, CALL_TRACE_EDITS, rounds=(0, 0, 0, 1))
        rows = rows_of(rng, trace)
        if len(rows) > 6 and rng.random() < .15:
            rows[6] = ('r', 'move $v0, $a0', 'sw $zero, ($v1)')
        if len(rows) > 3 and rng.random() < .5:
            rows[3] = ('r', rng.choice(['andi $v0, $v0, 0xffff', 'andi $v0, $v0, 65535']), rng.choice(['ANDI $a1, $v0, 0xFFFF', 'andi $a0, $v0, 65535', 'andi $v0, $v0, 0xffff', 'andi $a0, $v0, 0xffff']))
        return [mutate(rng, CALL_SRC, CALL_EDITS, rounds=(0, 0, 1, 1, 2)), rng.choice(["emit"] * 9 + ["x"]), header, rows]
    if k < .5:
        trace = mutate(rng, WALK_TRACE, WALK_TRACE_EDITS, rounds=(0, 0, 0, 1))
        return [mutate(rng, WALK_SRC, WALK_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["relocate"] * 9 + ["x"]), header, rows_of(rng, trace)]
    if k < .75:
        trace = mutate(rng, COUNTER_TRACE, COUNTER_TRACE_EDITS, rounds=(0, 0, 0, 1))
        return [mutate(rng, COUNTER_SRC, COUNTER_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["update"] * 9 + ["x"]), header, rows_of(rng, trace)]
    trace = mutate(rng, SLOT_TRACE, SLOT_TRACE_EDITS, rounds=(0, 0, 0, 1))
    return [mutate(rng, SLOT_SRC, SLOT_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["route"] * 9 + ["x"]), header, rows_of(rng, trace)]


FUNCTIONS = {"measured_kmc_lifetimes.variants": args}
