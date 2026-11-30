"""Generators for no_input_call_join (tests/module_diff.py): the module's own source, rows and callee definitions, mutated."""
from decomprepair.no_input_call_join import variants, witnesses

from . import common

SOURCE = """\
void *list_head(s8);
void visit(void)
{
    void *current;
    void *node;
    s32 mode;
    s32 port;
    current = initial();
    port = get_port();
    mode = 0;
    if (current == NULL) {
        mode = 1;
        node = list_head(port);
        goto check_mode;
    }
    node = next(current);
    if (choose(port)) {
        mode = 1;
    }
    check_mode:
    if (mode != 0) {
        current = NULL;
        inspect(node);
    }
    current = NULL;
    report(current);
}
"""
GETTER = 'extern s32 root; s32 list_head(void) { return root; }'
ROWS = [
    ['i', 'bnez $v0, .Lnext', 'bnez $v0, .Lelse'],
    [' ', 'move $a0, $s4', 'move $a0, $s4'],
    ['o', '', 'addiu $s3, $zero, 1'],
    [' ', 'jal list_head', 'jal list_head'],
    ['o', 'addiu $s3, $zero, 1', 'move $a0, $s4'],
    [' ', 'nop', 'nop'],
    ['<', 'move $v0, $s3', ''],
    ['r', 'beqz $v0, .Lskip', 'beqz $s3, .Lskip'],
    [' ', 'nop', 'nop'],
]
SRC_EDITS = [("list_head(port)", "list_head(advance())"), ("s32 port;", "volatile s32 port;"), ("    current = NULL;\n    report", "    report"),
             ("        mode = 1;", "        mode = 2;"), ("    check_mode:", "    escape(&current);\n    check_mode:"),
             ("    check_mode:", "    { s32 current; current = 0; }\n    check_mode:"), ("void *list_head(s8);", "void *list_head(s16);"),
             ("void *list_head(s8);", "void *list_head(u32);"), ("void *list_head(s8);", "s32 *list_head(s8);"), ("visit", "other"),
             ("if (current == NULL)", "if (node == NULL)"), ("s32 mode;", "s32 mode, port2;"), ("goto check_mode", "goto elsewhere"),
             ("mode != 0", "mode != 1"), ("s32 port;", "u8 port;"), ("void *node;", "void *node; void *spare;"),
             ("void *current;", "s32 current;"), ("inspect(node);", "inspect(current);"), ("list_head(port);", "list_head(port); list_head(0);"),
             ("void *list_head(s8);\n", "void *list_head(s8);\nvoid *other(s8);\n")]
GETTER_EDITS = [("(void)", "(int input)"), ("return root;", "return some();"), ("s32 list_head", "void *list_head"), ("s32 list_head", "u32 list_head"),
                ("s32 list_head", "void  *list_head"), ("s32 list_head", "s8 list_head"), ("extern s32 root;", "#define list_head x"), ("(void)", "( void )")]
ROW_EDITS = [("$s3", "$s4"), ("jal list_head", "jal other"), ("beqz $v0, .Lskip", "beqz $v0, .Lskip2"), ("move $v0, $s3", "move $v0, $s4"),
             ("addiu $s3, $zero, 1", "addiu $s3, $zero, 2"), ("beqz $s3,", "beqz $s4,"), ("move $a0, $s4", "move $a0, $a1")]
HEADERS = ["", "", "", "", "#define NULL ((void *) 0)", "#define NULL ((void *) 0)", "extern void *list_head(s8);", "#define mode x", "#include <a.h>"]


def make(rng):
    src = common.mutate(rng, SOURCE, SRC_EDITS)
    rows = [[common.mutate(rng, x, ROW_EDITS, rounds=(0, 0, 0, 0, 1)) if x else x for x in r] for r in ROWS]
    if rng.random() < .08:
        rows = rows[:rng.randint(0, len(rows))]
    if rng.random() < .05:
        rng.shuffle(rows)
    callees = {"list_head": common.mutate(rng, GETTER, GETTER_EDITS)}
    if rng.random() < .1:
        callees = {}
    if rng.random() < .1:
        callees["other"] = GETTER.replace("list_head", "other")
    return src, rows, callees


def args(rng):
    src, rows, callees = make(rng)
    return [src, rng.choice(["visit"] * 9 + ["nope"]), rows, rng.choice(HEADERS), callees]


def run(source, name, rows, header, callees):
    return variants(source, name, [tuple(r) for r in rows], header, callees)


def wit(rng):
    rows = make(rng)[1]
    return [rows]


def run_wit(rows):
    return witnesses([tuple(r) for r in rows])


FUNCTIONS = {"no_input_call_join.variants": args, "no_input_call_join.witnesses": wit}
WRAPPERS = {"no_input_call_join.variants": run, "no_input_call_join.witnesses": run_wit}
