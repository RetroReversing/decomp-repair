"""Generators for entry_pointer_capture: the do/while(0) frame-pointer block, its helper, the mode global and the target's assembly rows."""
from decomprepair import entry_pointer_capture as _m

SOURCE = '''
extern s8 state;
inline static s8 read_slot(char *obj, int offset) {
    return *((s8 *) (obj + offset));
}
void f(void *arg) {
    struct { void *object; } frame;
    void *actor;
    int slot;
    do {
        frame.object = *((void **) (((char *) arg) + 0x20));
        actor = *((void **) (((char *) arg) + 0x6C));
        slot = read_slot((char *) actor, 0x182);
    } while (0);
    if (state == 0) {
        dispatch(frame.object, actor, slot);
    }
}
'''

ROWS = [
    'lw $t0, 0x20($s2)',
    'lw $s1, 0x6c($s2)',
    'lui $v0, %hi(state)',
    'lb $v0, %lo(state)($v0)',
    'sw $t0, 0x64($sp)',
    'lb $s4, 0x182($s1)',
]

EDITS = [("0x20", "0x2C"), ("0x6C", "0x20"), ("state == 0", "state == 1"), ("state == 0", "mode == 0"), ("extern s8 state;", "extern int state;"),
         ("extern s8 state;", "extern signed char state;"), ("inline static s8", "static signed char"), ("    return *((s8 *) (obj + offset));", "    update();\n    return *((s8 *) (obj + offset));"),
         ("    do {", "    work();\n    do {"), ("frame.object", "frame.other"), ("void *object;", "int object;"), ("(obj + offset)", "(offset + obj)"),
         ("    int slot;\n", ""), ("read_slot((char *) actor, 0x182)", "read_slot((char *) actor, 0x18)"), ("void *actor;", "void *actor = 0;"),
         ("  while (0)", "  while (1)"), ("char *obj", "void *obj"), ("int offset", "s32 offset"), ("0x182", "386"), ("    } while (0);", "    } while (0);\n"),
         ("frame.object = *", "frame.object=*"), ("(((char *) arg) + 0x20)", "((char *) arg + 0x20)")]


def asm(rows):
    return '\n'.join(f'/* {index*4:06X} {0x80000000+index*4:08X} 00000000 */ {op}' for index, op in enumerate(rows))


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(EDITS)
        src = src.replace(old, new, 1)
    rows = list(ROWS)
    r = rng.random()
    if r < .1:
        rows[3:5] = [rows[4], rows[3]]
    elif r < .2:
        rows[4] = 'sw $a0, 0x64($sp)'
    elif r < .26:
        rows[5] = 'lb $s4, 0x180($s1)'
    elif r < .3:
        rows[1] = 'lw $s1, 0x6c($s3)'
    elif r < .34:
        rows = rows[:3]
    if rng.random() < .15:
        rows = [rng.choice(['nop', 'addiu $sp, $sp, -0x20', 'sw $ra, 0x1c($sp)'])] + rows
    a = asm(rows)
    if rng.random() < .05:
        a = rng.choice(["", None, "lb %hi"])
    return [src, "f" if rng.random() < .96 else "g", a]


FUNCTIONS = {"entry_pointer_capture.variants": args}
