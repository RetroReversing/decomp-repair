"""Generators for early_return_tree_switch (tests/module_diff.py): `if (s != m) { if (s >= m+1) { if (s != m+1) { return; } ...; return; } if (s != m-1) { return; } ...; return; }`."""
import random

TEMPLATE = '''int result, flag;
void process(int input) {
    int state;
    state = input;
    if (state != {M}) {
        if ({C}state >= {H}) {
            if (state != {H}) { return; }
            if (flag) { result = 20; }
            return;
        }
        if (state != {L}) { return; }
        result = 10;
        return;
    }
    result = 30;
}
'''
EDITS = [("int state;", "volatile int state;"), ("int state;", "static int state;"), ("int state;", "s32 state;"), ("int state;", "signed int state;"),
         ("int state;", "unsigned int state;"), ("state = input;", "state = input; { double state; state = 1; }"), ("state = input;", "escape(&state); state = input;"),
         ("state = input;", "escape(&(state)); state = input;"), ("result = 10;", "break; result = 10;"), ("result = 10;", "goto label; label: result = 10;"),
         ("result = 10;", "typedef int T; T x; result = 10;"), ("result = 10;", "struct { int x; } item; result = 10;"),
         ("if (flag) { result = 20; }", "state = 0; if (flag) { result = 20; }"), ("if (flag) { result = 20; }", "(state)++; if (flag) { result = 20; }"),
         ("if (flag) { result = 20; }", "state += 1; if (flag) { result = 20; }"), ("if (flag) { result = 20; }", "++(state); if (flag) { result = 20; }"),
         ("void process", "static void process"), ("result = 30;", "result = 30; return;"), ("return;\n    }\n    result", "return;\n    } else { flag = 2; }\n    result"),
         ("int result, flag;", "#define result r2\nint result, flag;"), ("int result, flag;", "#include <x.h>\nint result, flag;"), ("int result, flag;", "typedef short s32;\nint result, flag;"),
         ("int result, flag;", "typedef int s32;\nint result, flag;"), ("result = 20;", "int local = 2; result = local;"), ("result = 10;", "default: result = 10;"),
         ("input)", "input) { int g(int a) { return a; }"), ("result = 10;", "#if 1\n result = 10;\n#endif")]


def args(rng):
    m = rng.choice([1, 1, 2, 2, 5, 5, 0x10, 0x10, 300, 0x7ffffffe, 0x7fffffff, 0])
    mid = rng.choice([m] * 12 + [m + 1, m - 1])
    src = TEMPLATE.replace("{M}", str(mid)).replace("{H}", str(m + 1) if rng.random() < .97 else str(m + 2)).replace("{L}", str(m - 1) if rng.random() < .97 else str(m))
    src = src.replace("{C}", rng.choice(["", "", "(int) ", "(s32) ", "(signed int) "]))
    if rng.random() < .04:
        src = src.replace(">=", rng.choice([">", "<=", "=="]), 1)
    if rng.random() < .04:
        src = src.replace("!=", "==", 1)
    for _ in range(rng.choice([0] * 8 + [1, 1, 2])):
        old, new = rng.choice(EDITS)
        src = src.replace(old, new, 1)
    header = rng.choice([""] * 30 + ["#define state x", "#define s32 int", "#include <a.h>", "#define F(x) x"])
    flags = rng.choice([None] * 8 + [[], ["-O2"], ["-DX=1"], ["-O1", "-include", "a.h"], ["@args"], ["-G0"]])
    return [src, rng.choice(["process"] * 15 + ["q"]), header, flags]


FUNCTIONS = {"early_return_tree_switch.variants": args}
