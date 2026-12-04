"""Generators for measured_narrow_use (tests/module_diff.py): the module's own test sources (a helper with a byte narrowing, a
remainder after a halfword mask, a zero store, masked halfword merge, byte pack return, shared halfword index loops, a byte
loop back edge, a boolean byte flag) with instruction-diff rows that fire the repair, plus mutations of both."""
import random

from modgen.common import mutate

HELPER = """static inline u8 select(u8 *table, s32 key) {
    u32 byte;
    u32 result;
    byte = (u8) key;
    result = table[byte];
    if (result == byte) return 1;
    return 0;
}

s32 f(u8 *table, s32 key, s32 range) {
    s32 r;
    r = sample() & 0xffff;
    r = r % range;
    return r + select(table, key);
}
"""
HELPER_ROWS = [('i', 'andi $a0, $s1, 0xff', 'andi $v0, $v0, 0xffff'), ('i', 'andi $v0, $v0, 0xffff', 'andi $a0, $s1, 0xff'),
               ('r', 'andi $v1, $a0, 0xff', 'andi $a2, $v1, 0xff'), ('<', 'andi $v0, $a0, 0xff', '')]
HELPER_EDITS = [("result = table[byte];", "use(byte); result = table[byte];"), ("r = sample()", "set_ptr(&(r)); r = sample()"),
                ("u32 byte", "u16 byte"), ("(u8) key", "key"), ("& 0xffff", "& 0xff"), ("s32 r;", "u32 r;"), ("r % range", "r / range"),
                ("if (result == byte)", "if (byte == result)"), ("static inline u8", "static u8"), ("u8 *table, s32 key", "u8 *table"),
                ("return r +", "goto out; return r +"), ("0xffff;\n    r = r", "0xffff;\n    r = q")]

ZERO = 'extern s32 base;\nvoid f(s32 i) { *(s32 *)((i * 24) + base) = 0; }'
ZERO_EDITS = [("= 0", "= 1"), ("s32 *", "u32 *"), ("24", "0x18"), ("(i * 24) + base", "(i * 24) + i"), ("(s32 *)", "(s16 *)")]

MASKED = '''void f(void *p, u16 bits) {
    u16 value;
    if (p && (prepare(p), value = (M2C_FIELD(p, u16 *, 12) & 65520) | bits, M2C_FIELD(p, u16 *, 12) = value, ready())) {
        use(value);
    }
}'''
MASKED_EDITS = [("u16 bits", "s32 bits"), ("65520", "0xfff0"), ("12)", "16)"), ("u16 value", "s16 value"), ("volatile", "volatile")]
MASKED_EDITS += [("{\n    u16", "{\n    volatile u16"), (", bits", ", other"), ("& 65520", "& 65521")]

PACK = """s32 f(u32 input) {
    u32 word;
    word = ~input;
    return ((word << 8) | ((word >> 8) & 0xff)) & 0xffff;
}
"""
PACK_EDITS = [("u32 word;", "s32 word;"), ("word = ~input;", "word = ~input; escape(&word);"), ("0xff)", "0xfe)"), ("& 0xffff", "& 0xfff"),
              ("word = ~input;\n", "word = ~input;\n    if (x) {\n"), ("0xffff;\n", "0xffff;\n    use();\n"), ("<< 8", "<< 4"), ("& 0xff", "& 255")]

SHARED = """void f(void) {
    s32 i, best, score, index, player;
    s16 *winner;
    union { s16 *scores; void *other; } table;
    do {
        u16 slot = lookup((u16)i);
        score = table.scores[slot];
        if (best < score) { best = score; player = slot; }
        i++;
    } while (i < count);
    do {
        index = (u16)lookup((u16)i);
        score = table.scores[index];
        i++;
        best += *winner == score;
    } while (i < count);
}
"""
SHARED_EDITS = [("s16 *winner", "volatile s16 *winner"), ("    do {\n        index", "    use(index);\n    do {\n        index"), ("s32 i, best, score, index, player;", "s32 i, best, score, player;"),
                ("player = slot;", "player = index;"), ("lookup((u16)i)", "other((u16)i)"), ("best < score", "score < best"), ("i++;\n    } while (i < count);\n    do", "i++;\n    } while (i < count);\n    use(score);\n    do"),
                ("s32 i, best", "s32 slot, i, best")]

BACKEDGE = """void f(u8 *start) {
    u8 *ptr = start;
    long raw;
    s32 phase;
    u32 opcode;
    raw = *ptr;
    if (((u8)raw) != 12) {
        opcode = raw & 255;
        do {
            switch (opcode) {
            case 1: raw *= 2; ptr += raw; break;
            default: ptr++; break;
            }
            phase = *ptr;
            opcode = phase & 255;
        } while (phase != 12);
    }
}
"""
BACKEDGE_EDITS = [("    }\n}", "    }\n    use(raw);\n}"), ("u8 *ptr", "volatile u8 *ptr"), ("phase != 12", "phase != 13"), ("long raw", "u8 raw"), ("s32 phase", "u8 phase"),
                  ("default: ptr++; break;", "default: goto done; break;"), ("& 255;\n        do", "& 0xff;\n        do"), ("u8 *ptr = start;", "u8 *ptr;"),
                  ("phase = *ptr;", "phase = *ptr; use(&raw);")]

BOOLEAN = """void f(void) {
    s32 flag;
    s32 value;
    flag = 0;
    if (ready) {
        value = state != 7;
        flag = (u8)value;
    }
    if (flag & 0xff) work();
}
"""
BOOLEAN_EDITS = [("if (flag & 0xff) work();", "work(&flag);"), ("flag = 0;", "flag = 256;"), ("state != 7", "state == 7"), ("(u8)value", "value"), ("s32 value", "u8 value"),
                 ("flag & 0xff", "flag"), ("flag = 0;", "flag = 0; flag = 0;")]


def row(mark, a, b=None):
    return (mark, a, a if b is None else b)


def random_rows(rng):
    pool = ["andi $v0, $v0, 0xffff", "andi $a0, $s1, 0xff", "andi $v1, $a0, 0xff", "sll $v0, $v1, 1", "lbu $a0, ($t0)", "nop", "jal lookup",
            "sltu $v0, $zero, $v0", "move $s0, $v0", "sb $zero, ($v0)", "sw $zero, ($v0)", "lhu $v0, 12($a0)", "or $v1, $v0, $a1", "addu $v0, $v0, $s2", "lh $a0, ($v0)"]
    return [(rng.choice([" ", "r", "i", "|", "<"]), rng.choice(pool), rng.choice(pool + [""])) for _ in range(rng.randint(0, 8))]


def variants_case(rng):
    k = rng.randrange(7)
    if k == 0:
        return [mutate(rng, HELPER, HELPER_EDITS), "f", [list(r) for r in (HELPER_ROWS if rng.random() < .85 else random_rows(rng))]]
    if k == 1:
        src = mutate(rng, ZERO, ZERO_EDITS)
        reg = rng.choice(["$v0", "$v0", "$v1"])
        rows = [row(' ', 'jr $ra'), ('|', rng.choice(['sb', 'sh']) + ' $zero, ' + rng.choice(["($v0)", "0($v0)", "0x0($v0)"]), f'sw $zero, ({reg})')]
        return [src, "f", rows if rng.random() < .9 else random_rows(rng)]
    if k == 2:
        src = mutate(rng, MASKED, MASKED_EDITS)
        rows = [row(' ', op) for op in ('lhu $v0, 12($a0)', 'lw $a2, 8($a0)', 'andi $v0, $v0, 0xfff0')]
        rows += [('r', 'or $v1, $v0, $a1', rng.choice(['or $v1, $a1, $v0', 'or $v1, $a1, $v0', 'or $v1, $v0, $a1']))]
        rows += [row(' ', op) for op in ('beqz $a2, 40', rng.choice(['sh $v1, 12($a0)', 'sh $v1, 12($a0)', 'sh $v1, 16($a0)']))]
        if rng.random() < .15:
            rows = rows[:-1]
        return [src, "f", rows]
    if k == 3:
        src = mutate(rng, PACK, PACK_EDITS)
        reg = rng.choice(["$a2", "$a2", "$a1"])
        rows = [('r', f'sll $v1, {reg}, 8', f'sll $v0, {reg}, 8'), ('r', f'srl $v0, {reg}, 8', f'srl $v1, {reg}, 8'), ('r', 'andi $v0, $v0, 0xff', 'andi $v1, $v1, 0xff'),
                ('r', f'or {reg}, $v1, $v0', 'or $v0, $v0, $v1'), ('r', f'andi $v0, {reg}, 0xffff', 'andi $v0, $v0, 0xffff')]
        if rng.random() < .15:
            rows = rows[:-1]
        if rng.random() < .1:
            rows[2] = ('r', 'andi $v0, $v0, 0xfe', 'andi $v1, $v1, 0xff')
        return [src, "f", rows]
    if k == 4:
        return [mutate(rng, HELPER, HELPER_EDITS) if rng.random() < .3 else HELPER, "f", random_rows(rng) + [list(r) for r in HELPER_ROWS[:rng.randint(0, 4)]]]
    return [mutate(rng, PACK, PACK_EDITS), "f", random_rows(rng)]


def shared_case(rng):
    src = mutate(rng, SHARED, SHARED_EDITS)
    rows = []
    carriers = ['$a0', '$v0'] if rng.random() < .9 else ['$a0', '$a0']
    for carrier in carriers:
        rows += [(' ', 'jal lookup', 'jal lookup'), (' ', 'andi $a0, $s0, 0xffff', 'andi $a0, $s0, 0xffff'),
                 ('r', 'andi $v1, $v0, 0xffff', f'andi {carrier}, $v0, 0xffff'), ('r', 'sll $v0, $v1, 1', f'sll $v0, {carrier}, 1'),
                 (' ', 'addu $v0, $v0, $s2', 'addu $v0, $v0, $s2'), ('r', 'lh $a0, ($v0)', 'lh $v1, ($v0)')]
    if rng.random() < .1:
        rows = rows[:6]
    if rng.random() < .1:
        rows[rng.randrange(len(rows))] = (rng.choice([' ', 'r']), rng.choice(['nop', 'jal lookup', 'sll $v0, $v1, 1']), rng.choice(['nop', 'jal other']))
    return [src, "f", rows]


def backedge_case(rng):
    src = mutate(rng, BACKEDGE, BACKEDGE_EDITS)
    rows = [('r', 'lbu $a0, ($t0)', 'lbu $v0, ($t0)'), ('r', 'bne $a0, $t1, 0x38', 'bne $v0, $t1, 0x38'), ('r', 'andi $v1, $a0, 0xff', 'andi $v1, $v0, 0xff')]
    if rng.random() < .15:
        rows = rows[:-1]
    if rng.random() < .1:
        rows[1] = ('r', 'bne $a0, $t1, 0x38', 'bne $v0, $t2, 0x38')
    return [src, "f", rows]


def boolean_case(rng):
    src = mutate(rng, BOOLEAN, BOOLEAN_EDITS)
    rows = [(' ', 'sltu $v0, $zero, $v0', 'sltu $v0, $zero, $v0') if rng.random() < .7 else (' ', 'sltiu $v0, $v1, 1', 'sltiu $v0, $v1, 1'),
            ('|', 'move $s0, $v0', 'andi $s0, $v0, 0xff')]
    if rng.random() < .15:
        rows = rows[1:]
    return [src, "f", rows]


FUNCTIONS = {"measured_narrow_use.variants": variants_case, "measured_narrow_use.shared_halfword_index_variants": shared_case,
             "measured_narrow_use.byte_backedge_variants": backedge_case, "measured_narrow_use.boolean_byte_carriers": boolean_case}
