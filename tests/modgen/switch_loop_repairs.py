"""Generators for switch_loop_repairs.variants: the module's own test sources (a switch arm of signed byte loads, two counted record
loops, a counter, a record index snapshot) mutated so each family fires, half-fires or declines."""
from decomprepair import switch_loop_repairs as module

from . import common

HEADER = '''
typedef signed char s8;
typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef int s32;
'''
SWITCH = '''
void f(void) {
    char key[4];
    u16 row;
    u16 column;
    switch (key[0]) {
    case 3:
        row = (s8)key[1] - '0';
        column = (s8)key[2] - '1';
        break;
    }
}
'''
RECORD = '''
typedef struct {
    u8 value;
    volatile u8 cleared;
    u8 flags;
} Cell;
typedef struct {
    Cell cells[3][3];
    u32 values[3];
} Record;
typedef struct {
    u32 value;
    s32 flags;
} Input;
extern u8 count;
extern Cell left[3];
extern Cell right[3];
#define CONVERT(x) ((u32)((x) * 2))
'''
LOOP_BODY = '''
    for (i = 0; i < 3;) {
        previous = i++;
        value = CONVERT(input->value);
        ARRAY[previous].value = value;
        flag = *(volatile s32 *)&input->flags;
        ARRAY[previous].cleared = 0;
        ARRAY[previous].flags = flag;
    }
'''
LOOPS = RECORD+'''
void f(Input *input) {
    u16 i;
    u16 previous;
    u32 value;
    u8 flag;
'''+LOOP_BODY.replace('ARRAY','left')+LOOP_BODY.replace('ARRAY','right')+'}\n'
COUNTER_SOURCE = RECORD+'''
void f(Input *input, Record *bank) {
    u8 saved;
    u16 index;
    Record *record;
    index = 1;
    record = bank;
    saved = count;
    (*(volatile u32 *)&record->values[index]) = input->value;
    count = saved + 1;
}
'''
POINTER = RECORD+'''
u32 read_value(u32);
void f(Input *input, Record *bank) {
    u16 index;
    u16 i;
    u8 flag;
    u32 *value;
    Record *record;
    index = 1;
    record = bank;
    value = &record->values[index];
    *value = input->value;
    for (i = 0; i < 3; i++) {
        record->cells[index][i].value = read_value(*value);
        flag = *(volatile s32 *)&input->flags;
        record->cells[index][i].cleared = 0;
        record->cells[index][i].flags = flag;
    }
}
'''



EDITS = [
    ("        row =", "        if (column)\n        row ="), ("key[2]", "key[4]"), ("key[1]", "key[2]"), ("(s8)", "(u8)"), ("(s8)key[2]", "(signed char)key[2]"), ("'0'", "48"), ("column = ", "column += "),
    ("    switch (key[0]) {\n    case 3:", "    switch (key[0]) {\n    case 3: x = 1; case 4:"), ("break;", "break; case 7:"), ("u16 row;", "u16 row; u16 row2;"), ("char key[4];", "char key[2];"),
    ("        previous =", "        if (i) continue;\n        previous ="), ("u16 previous;", "u8 previous;"), ("u16 i;", "u32 i;"), ("((u32)((x) * 2))", "((float)((x) * 2))"), ("((u32)((x) * 2))", "((u32)((x)++))"),
    ("    u8 flag;", "    u8 flag;\n    OBSERVE();"), ("i < 3", "i < 0"), ("i < 3", "i < 70000"), ("value = CONVERT(input->value);", "value = input->value;"), ("flag = *(volatile s32 *)&input->flags;", "flag = 1;"),
    ("u32 value;", "u16 value;"), ("left[previous]", "left[flag][previous]"), ("left[3];", "left[3][3];"), ("ARRAY", "left"), (".cleared = 0;", ".cleared = 1;"), ("        ARRAY[previous].flags = flag;", "        ARRAY[previous].flags = flag; i++;"),
    ("    *value =", "    save_ptr(value);\n    *value ="), ("    for (", "    record = input;\n    for ("), ("    *value =", "    index++;\n    *value ="), ("u32 *value;", "u16 *value;"), ("read_value(*value)", "read_value(1)"),
    ("volatile u8 cleared;", "u8 cleared;"), ("    }\n}", "    }\n    read_value(flag);\n}"), ("    }\n}", "    }\n    OBSERVE();\n}"), ("extern u8 count;", "extern u16 count;"), ("    count =", "    if (index)\n    count ="),
    ("saved + 1", "saved + 2"), ("u8 saved;", "u16 saved;"), ("    saved = count;", "    saved = count; saved = 2;"), ("(*(volatile u32 *)&record->values[index])", "(*(volatile u16 *)&record->values[index])"), ("index = 1;", "index = 1; goto done;"),
    ("typedef unsigned short u16;", "typedef unsigned int u16;"), ("typedef signed char s8;", "typedef int s8;"), ("#define CONVERT(x) ((u32)((x) * 2))", "#define CONVERT(x) ((u32)((x) * 2));"),
]
BASES = [SWITCH, LOOPS, LOOPS, COUNTER_SOURCE, COUNTER_SOURCE, POINTER, POINTER]
HEADERS = [HEADER] * 12 + ["", HEADER.replace("typedef unsigned int u32;", "typedef unsigned short u32;"), HEADER + "#define OBSERVE() consume(previous)\n", HEADER + "typedef float s32;\n"]


def args(rng):
    base = rng.choice(BASES)
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    return [src, "f" if rng.random() < .97 else "g", rng.choice(HEADERS), rng.random() < .5]


def py(source, name, header, flag):
    return module.variants(source, name, header, include_exact_only=flag)


FUNCTIONS = {"switch_loop_repairs.variants": args}
WRAPPERS = {"switch_loop_repairs.variants": py}
