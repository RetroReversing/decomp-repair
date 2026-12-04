"""Generators for untouched_slot_passthrough (tests/module_diff.py): the three sources and listings of tests/test_untouched_slot_passthrough.py
(early arm leaving $a0 alone, the constant drafted for two calls, another arm's $a0 write) with mutations."""
from .common import mutate, test_constants

_C = test_constants("untouched_slot_passthrough")
SOURCE, ASM, ARMS, ARMS_ASM, ARM_SOURCE, ARM_ASM = (_C[k] for k in ("SOURCE", "ASM", "ARMS", "ARMS_ASM", "ARM_SOURCE", "ARM_ASM"))

SRC_EDITS = [
    ("        other();\n    }\n", "    }\n"), ("        other();\n    }\n", "        arg0 = 0;\n    }\n"), ("go(arg0, 1);", "go(arg0, 1);\n        go(arg0, 1);"), ("M2C_UNK go();", "M2C_UNK go(s32);"),
    ("M2C_UNK go();", "M2C_UNK go(s32, s32);"), ("M2C_UNK go();", "M2C_UNK go(void *, ...);"), ("go((void *)1)", "go((void *)0x10)"), ("go((void *)1)", "go(1)"), ("go((void *)1)", "go(2, 1)"),
    ("void f(void *arg0)", "void f(void)"), ("void f(void *arg0)", "void f(void *arg0, s32 b)"), ("void f(void *arg0)", "void f(void *arg0, ...)"), ("go(arg0, 1);", "go(1, 1);"),
    ("go(arg0, 1)", "go(arg0 + 1, 1)"), ("M2C_FIELD(arg0, s32 *, 0x7C) != 0", "D_80100000 != 3"), ("return;", "return; arg0++;"), ("return;", "foo(&arg0); return;"),
    ("M2C_UNK other();", "M2C_UNK other();\nM2C_UNK go(s32, s32);"), ("go((void *)1)", "go((u8 *)-1)"), ("go((void *)1)", "go((void *)010)"), ("go((void *)1)", "go((void *) 0b11)"),
]
ARMS_EDITS = [
    ("stop(0x21)", "stop(0x22)"), ("stop(0x21)", "stop(0x21, 0x21)"), ("stop(0x21)", "stop(33)"), ("stop(0x21)", "stop(0x0021)"), ("go((void *)0x21, 0x80)", "go((void *)0x21, 0x80, 1)"),
    ("            go(arg0, 0xD, 0x80);\n        } else {\n            go(arg0, 0x13, 0x80);\n        }", "            go(arg0, 0xD, 0x80);\n            go(arg0, 0x13, 0x80);\n        }"),
    ("        if (M2C_FIELD(arg0, s32 *, 0x78) != 0) {\n            go(arg0, 0xD, 0x80);\n        } else {\n            go(arg0, 0x13, 0x80);\n        }\n",
     "        go(arg0, 0xD, 0x80);\n        go(arg0, 0x13, 0x80);\n"),
    ("M2C_UNK stop(M2C_UNK);", "M2C_UNK stop(M2C_UNK, M2C_UNK);"), ("M2C_UNK stop(M2C_UNK);", "M2C_UNK stop();"), ("M2C_UNK stop(M2C_UNK);", "M2C_UNK stop(M2C_UNK, ...);"),
    ("s32 f(void *arg0)", "s32 f(void)"), ("other(0xC, 0x80)", "other(0xC, 0x80, 1)"), ("join();", "join();\n            stop(0x21);"), ("go((void *)0x21, 0x80)", "go((void *)0x80, 0x80)"),
    ("D_C = 0;", "arg0 = 0;"), ("0xD, 0x80", "0xD, 0x21"),
]
ARM_EDITS = [
    ("void f(void)", "void f(s32 arg0)"), ("void f(void)", "void f(s32 a, s32 b)"), ("open_it(D_80100004)", "open_it(D_80100004, 1)"), ("s32 open_it();", "s32 open_it(s32);"),
    ("s32 open_it();", "s32 open_it(s32, s32);"), ("D_80100004 += 1;", "D_80100004 += 1; arg0 = 1;"), ("return;", "return; open_it(1);"), ("void f(void)", "void f(void) /* c */"),
    ("open_it(D_80100004)", "open_it(D_80100004 + 1)"), ("extern s32 D_80100000;", "extern s32 D_80100000;\nvoid f(void);"),
]
ASM_EDITS = [
    ("/* 18 80001018 3C028010 */", "/* 16 80001016 00002021 */  addu       $a0, $zero, $zero\n/* 18 80001018 3C028010 */"), ("jal        go", "jal        other"), ("beqz       $v0, .L1", "nop"),
    ("addiu     $a1, $zero, 0x1", "addiu     $a1, $zero, 0x2"), ("addu       $a0, $s1, $zero", "addu       $a0, $s2, $zero"), ("jal        other", "jal        go"), ("j          .L3", "nop"),
    ("jal        go\n/* 2C 8000102C 24050001 */  addiu      $a1, $zero, 0x1", "jal        go\n/* 2C 8000102C 24050001 */  addiu      $a2, $zero, 0x1"),
    ("addiu     $a1, $zero, 0x1\n/* 30", "addiu     $a1, $zero, 0x1\n/* 2E */  addu $a0, $a2, $zero\n/* 30"),
]
ARMS_ASM_EDITS = [("jal        stop", "jal        other"), ("addiu     $a1, $zero, 0x21", "addiu     $a1, $zero, 0x22"), ("jal        join", "jal        go"), ("addu       $a0, $s0, $zero", "nop"),
                  ("beqz       $v0, .Lb", "nop"), ("j          .Lc", "nop"), ("addiu     $a2, $zero, 0x80\n/* 54", "addiu     $a2, $zero, 0x81\n/* 54")]
ARM_ASM_EDITS = [("lw         $a0, %lo(D_80100004)($a1)", "lw         $a0, %lo(D_80100004)($a2)"), ("j          .L2", "nop"), ("jal        open_it", "jal        other"),
                 ("lw         $a1, %lo(D_80100004)($s0)", "addu       $a0, $zero, $zero"), ("beqz       $v0, .L1", "bnez       $v0, .L1")]
HEADERS = ["", "", "", "void go(s32, s32, s32);", "void go(s32, s32);", "void f(void *);", "void f(s32);", "void f(s32, s32);", "M2C_UNK stop(void);", "void stop(s32);"]
CALLEES = ["", "", "", "void go(s32 arg0) {\n}\n", "void go(s32 a, s32 b) {\n}\n", "void go(s32 a, s32 b, s32 c) {\n}\n", "void stop(void) {\n}\n", "void stop(s32 a) {\n}\n"]


def args(rng):
    k = rng.random()
    header, callees = rng.choice(HEADERS), rng.choice(CALLEES)
    if k < .45:
        src, asm, name = mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 1, 1, 2)), mutate(rng, ASM, ASM_EDITS, rounds=(0, 0, 1, 1)), "f"
    elif k < .8:
        src, asm, name = mutate(rng, ARMS, ARMS_EDITS, rounds=(0, 0, 1, 1, 2)), mutate(rng, ARMS_ASM, ARMS_ASM_EDITS, rounds=(0, 0, 1, 1)), "f"
    else:
        src, asm, name = mutate(rng, ARM_SOURCE, ARM_EDITS, rounds=(0, 0, 1, 1)), mutate(rng, ARM_ASM, ARM_ASM_EDITS, rounds=(0, 0, 1)), "f"
    if rng.random() < .03:
        asm = ""
    if rng.random() < .03:
        name = "nope"
    return [src, name, asm, header, callees]


FUNCTIONS = {"untouched_slot_passthrough.variants": args}
