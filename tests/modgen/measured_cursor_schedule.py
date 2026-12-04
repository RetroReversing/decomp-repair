"""Generators for measured_cursor_schedule (tests/module_diff.py): the four schedules of tests/test_measured_cursor_schedule.py
(call clamp, context reload, masked list cursor, paired record cursor) with mutations of the rows, the listing and the draft."""
import re

from decomprepair import measured_cursor_schedule as repair

from .common import mutate


def with_labels(normalized):
    base = 0x80100DB0
    labels = {int(index): f'.L{base + int(index) * 4:08X}' for index in re.findall(r'@(\d+)', normalized)}
    result = []
    for i, insn in enumerate(normalized.splitlines()):
        if i in labels:
            result.append(labels[i] + ':')
        result.append(re.sub(r'@(\d+)', lambda match: labels[int(match[1])], insn))
    return '\n'.join(result)


CLAMP_ROWS = [
    (' ', 'jal read', 'jal read'), (' ', 'nop', 'nop'), ('o', '', 'addiu $a0, $sp, 0x20'), (' ', 'nor $v1, $zero, $v0', 'nor $v1, $zero, $v0'),
    (' ', 'sra $v1, $v1, 0x1f', 'sra $v1, $v1, 0x1f'), (' ', 'and $v0, $v0, $v1', 'and $v0, $v0, $v1'), ('o', 'addiu $a0, $sp, 0x20', ''),
    (' ', 'lui $a1, %hi(fmt)', 'lui $a1, %hi(fmt)'), (' ', 'addiu $a1, $a1, %lo(fmt)', 'addiu $a1, $a1, %lo(fmt)'), (' ', 'jal write', 'jal write'),
    (' ', 'andi $a2, $v0, 0xffff', 'andi $a2, $v0, 0xffff'),
]
CLAMP_SRC = """
void stage(void) {
    s32 value;
    u8 buffer;
    value = read();
    write(&buffer, &fmt, value & ((s32) ~value >> 0x1F) & 0xFFFF);
}
"""
CLAMP_EDITS = [("\n}", "\n    keep(value);\n}"), ("value = read();", "value = read(1, 2);"), ("0x1F", "31"), ("u8 buffer;", "u8 buffer.x;"), ("&fmt", "&other"), ("write(", "put("), ("s32 value;", "s32 value;\n    s32 z;"),
               ("value = read()", "  value  =  read()"), ("0xFFFF", "0xFF"), ("&buffer", "&buffer.field.sub"), ("void stage", "void stage2"), ("read()", "next()"), ("    value", "\tvalue")]
CLAMP_ROW_EDITS = [("jal read", "jal next"), ("lui $a1, %hi(fmt)", "lui $a1, %hi(other)"), ("sra $v1, $v1, 0x1f", "sra $v1, $v1, 0x1e"), ("addiu $a0, $sp, 0x20", "addiu $a0, $sp, 32"),
                   ("addiu $a0, $sp, 0x20", "addiu $a1, $sp, 0x20"), ("andi $a2, $v0, 0xffff", "andi $a2, $v0, 0xfff"), ("nop", "sll $zero, $zero, 0")]

CTX_BASE = ['jal enter', 'move $s0, $a0', 'lui $a0, %hi(state)', 'lw $a0, %lo(state)($a0)', 'sw $s0, 8($a0)', 'lw $a1, 8($a0)', 'addiu $v1, $zero, 1', 'sh $v1, ($a0)',
            'lw $v1, 4($a1)', 'sw $v1, 0xc($a0)', 'jal leave', 'move $a0, $v0']
CTX_SRC = """
void configure(void *mode) {
    s32 key;
    void *selected;
    key = enter();
    selected = ((State*)state)->field_8;
    ((State*)state)->field_8 = mode;
    ((State*)state)->field_0 = 1;
    ((State*)state)->field_C = (s32) M2C_FIELD(selected, s32 *, 4);
    leave(key, selected);
}
"""
CTX_EDITS = [("field_8 = mode", "field_4 = mode"), ("field_0 = 1", "field_0 = 2"), ("(State*)state)->field_C", "(Other*)state)->field_C"), ("leave(key, selected)", "leave(selected, key)"), ("enter()", "enter(1)"),
             ("selected = ((State*)state)->field_8;", "selected = ((State*)state)->field_8;\n    use(selected);"), ("s32 key;", "s32 key; s32 q;"), ("M2C_FIELD(selected, s32 *, 4)", "M2C_FIELD(selected, s32 *, 8)"),
             ("field_8", "field_0x8"), ("void configure", "void configure2"), ("void *selected;", "void *selected, *other;")]
CTX_ROW_EDITS = [("sw $s0, 8($a0)", "sw $s0, 12($a0)"), ("lw $a1, 8($a0)", "lw $a1, 12($a0)"), ("jal enter", "jal enter2"), ("move $s0, $a0", "move $s1, $a0"), ("sw $v1, 0xc($a0)", "sw $v1, 0x10($a0)"),
                 ("jal leave", "jal leave2"), ("lw $a0, %lo(state)($a0)", "lw $a0, %lo(other)($a0)")]

REC_SRC = """
void put(void *root, s32 page, s32 key, s32 value) {
    char *cursor; s32 i; void *entry; void *dest;
    entry = M2C_FIELD(root, s32 *, 0x10) + ((page & 0xFFFF) * 0x14);
    cursor = M2C_FIELD(entry, s32 **, 4);
    i = 0;
    if (M2C_FIELD(entry, u8 *, 0xF) != 0) {
        dest = (void *)(cursor); dest = (void *)((char *)dest + (s32)(8));
scan:
        if (*(s32 *)cursor != key) { i += 1; goto next; }
        if (M2C_FIELD(dest, s8 *, -4) == 0) {
            M2C_FIELD(dest, s32 *, 0) = value;
        } else {
            i += 1;
next:
            cursor += 0xC; dest += 0xC;
            if ((u32) (i & 0xFFFF) >= (u8) M2C_FIELD(entry, u8 *, 0xF)) {
            } else { goto scan; }
        }
    }
}
"""
REC_EDITS = [("0x14", "20"), ("0xC;", "12;"), ("(u8) M2C", "(u32) M2C"), ("void put(void *root, s32 page, s32 key, s32 value)", "void put(void *root, s32 page, s32 value, s32 key)"), ("goto next;", "goto skip;"),
             ("s8 *, -4", "u8 *, -4"), ("char *cursor;", "u8 *cursor;"), ("i = 0;", "i = 1;"), ("scan:", "scan2:"), ("entry = M2C_FIELD(root, s32 *, 0x10)", "entry = M2C_FIELD(root, s32 *, 0x14)"),
             ("{\n            } else { goto scan; }", "{ } else { goto scan; }"), ("key", "k2"), ("void put", "static void put"), ("dest +=", "dest -="), ("void *dest;", "void *dest; s32 w;")]
REC_ASM_EDITS = [("lb $v0, -4", "lbu $v0, -4"), ("addiu $t0, $t0, 1", "addiu $t0, $t0, 2"), ("sw $a3, 0($a0)", "sw $a2, 0($a0)"), ("lw $v1, 16($a0)", "lw $v1, 20($a0)"), ("bnez $v0, @11", "bnez $v0, @12"),
                 ("j @25", "j @24"), ("addiu $a0, $a0, 12", "addiu $a0, $a0, 8"), ("nop", "nop\nnop")]

LIST_ASM = repair._LIST.pattern.replace('\\', '')
for _k, _g, _v in (('sym', 'w+', 'state'), ('global', 'd+', '64'), ('head', 'd+', '24'), ('flags', 'd+', '12'), ('bit', 'd+', '8'), ('next', 'd+', '4')):
    LIST_ASM = LIST_ASM.replace(f'(?P<{_k}>{_g})', _v).replace(f'(?P={_k})', _v)
LIST_SRC = """
void flag(s32 key) {
    s32 i; void *node;
    node = *M2C_FIELD(M2C_FIELD(&state, void **, 64), void ***, 24);
    i = 0;
    if (node != NULL) {
loop:
        if ((i & 0xFF) == (key & 0xFF)) {
            M2C_FIELD(node, s32 *, 12) = (s32) (M2C_FIELD(node, s32 *, 12) | 8);
            return;
        }
        node = M2C_FIELD(node, void **, 4);
        i += 1;
        if (node == NULL) { } else { goto loop; }
    }
}
"""
LIST_EDITS = [("| 8", "| 16"), ("if (node == NULL) { } else { goto loop; }", "if (node != NULL) { goto loop; }"), ("key", "k"), ("64)", "0x40)"), ("&state", "&other"), ("i += 1;", "__repair_rows: { do { do { i += 1; } while (0); } while (0); } if (0) goto __repair_rows;"),
              ("void flag(s32 key)", "void flag(s32 key, s32 b)"), ("(i & 0xFF)", "(i & 0xFE)"), ("s32 i; void *node;", "s32 i; void *node; s32 z;"), ("return;", "return; z = 1;"), ("loop:", "again:")]
LIST_ASM_EDITS = [("bnez $v1, @7", "bnez $v1, @8"), ("ori $v0, $v0, 8", "ori $v0, $v0, 16"), ("nop", "nop\nnop"), ("andi $a0, $a0, 255", "andi $a0, $a0, 127"), ("lw $v1, 4($v1)", "lw $v1, 8($v1)")]


def rows_9(rng, kind):
    if kind == 'list':
        rows = [('r', 'lw $v1, ($v0)', 'lw $a2, ($v0)')] * 8 + [('i', 'bnez $v1, 28', 'bnez $a2, 24')]
    else:
        rows = [('r', 'addiu $a0, $a1, 8', 'addiu $a0, $t0, 8')] * 9
    if rng.random() < .1:
        rows = list(rows)
        rows[rng.randrange(9)] = ('o', 'nop', '')
    if rng.random() < .1:
        rows = [(' ', 'nop', 'nop')] * rng.randint(0, 4) + list(rows)
    if rng.random() < .1:
        rows = rows[:-1]
    return rows


def moved(target, earlier, later, before):
    rows = [(' ', line, line) for line in target]
    line = rows[earlier][1]
    rows[earlier] = ('o', line, '') if before else ('o', '', line)
    rows.insert(later, ('o', '', line) if before else ('o', line, ''))
    return rows


def args(rng):
    k = rng.random()
    header = rng.choice(["", "", "", "", "__repair_cursor_x"])
    if k < .25:
        rows = [(m, mutate(rng, a, CLAMP_ROW_EDITS, rounds=(0, 0, 0, 1)), b) for m, a, b in CLAMP_ROWS]
        if rng.random() < .1:
            rows = rows[:rng.randint(0, 10)]
        return [mutate(rng, CLAMP_SRC, CLAMP_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["stage"] * 9 + ["x"]), header, rows, ""]
    if k < .5:
        base = [mutate(rng, line, CTX_ROW_EDITS, rounds=(0, 0, 0, 1)) for line in CTX_BASE]
        rows = moved(base, 4, 7, rng.random() < .85)
        return [mutate(rng, CTX_SRC, CTX_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["configure"] * 9 + ["x"]), header, rows, ""]
    if k < .75:
        asm = with_labels(mutate(rng, repair._RECORD, REC_ASM_EDITS, rounds=(0, 0, 0, 1)))
        return [mutate(rng, REC_SRC, REC_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["put"] * 9 + ["x"]), header, rows_9(rng, 'rec'), asm]
    asm = with_labels(mutate(rng, LIST_ASM, LIST_ASM_EDITS, rounds=(0, 0, 0, 1)))
    return [mutate(rng, LIST_SRC, LIST_EDITS, rounds=(0, 0, 1, 1)), rng.choice(["flag"] * 9 + ["x"]), header, rows_9(rng, 'list'), asm]


FUNCTIONS = {"measured_cursor_schedule.variants": args}
