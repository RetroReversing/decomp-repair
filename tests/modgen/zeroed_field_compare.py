"""Generators for zeroed_field_compare (tests/module_diff.py): the chained-field and early-return-guard sources of its tests, mutated."""
from modgen.common import mutate

CHAINED = '''void f(void *arg0) {
    M2C_FIELD(arg0, u8 *, 0x10) = 0U;
    M2C_FIELD(arg0, s8 *, 0x11) = 0;
    if (((u8) M2C_FIELD(arg0, u8 *, 0x10) >= (u8) M2C_FIELD(&gLimits, u8 *, 0)) && (M2C_FIELD(&gLimits, u8 *, 1) == 0)) {
        spawn(arg0);
    }
}
'''
GUARDS = '''typedef struct {
    u8 first;
    u8 second;
} Limits;
extern Limits gLimits;
void f(Obj *self) {
    self->done = 0;
    self->made = 0;
    if (self->done < gLimits.first) {
        return;
    }
    if (gLimits.second != 0) {
        return;
    }
    spawn(self);
}
'''
EDITS = [
    (">= (u8) M2C_FIELD(&gLimits, u8 *, 0)", "!= 5"), ("&gLimits, u8 *, 1", "&gLimits, s8 *, 1"), ("u8 second;", "s8 second;"),
    ("&& (M2C_FIELD(&gLimits, u8 *, 1) == 0)", "&& reset(arg0) && (M2C_FIELD(&gLimits, u8 *, 1) == 0)"),
    ("    self->made = 0;\n", "    self->made = 0;\n    reset(self);\n"), ("== 0)", "!= 0)"), ("(M2C_FIELD(&gLimits, u8 *, 1) == 0)", "!M2C_FIELD(&gLimits, u8 *, 1)"),
    ("gLimits.second != 0", "!gLimits.second"), ("gLimits.second != 0", "gLimits.second == 0U"), ("        return;\n    }\n    spawn", "        return;\n    }\n    else {}\n    spawn"),
    ("    self->made = 0;\n", "    self->made = 0;\n    self->extra[2] = 0;\n"), ("u8 *, 0x10) = 0U", "u16 *, 0x10) = 0U"), ("self->done < gLimits.first", "(u8) self->done < gLimits.first"),
    ("{\n        return;\n    }\n    if", "return;\n    if"), ("(u8) M2C_FIELD(arg0, u8 *, 0x10)", "M2C_FIELD(arg0, u32 *, 0x10)"),
    ("== 0))", "== 0U))"), ("void f(void *arg0) {\n", "void f(void *arg0) {\n    x = 1;\n"), ("spawn(arg0);", "spawn(arg0); M2C_FIELD(arg0, u8 *, 2) = 0;"),
    ("M2C_FIELD(arg0, s8 *, 0x11) = 0;", "M2C_FIELD(arg0, s8 *, 0x11) = 1;"), ("u8 first;", "u16 first;"), ("typedef struct {", "typedef struct Q {"),
]


def args(rng):
    src = rng.choice([CHAINED, GUARDS])
    src = mutate(rng, src, EDITS, rounds=(0, 1, 1, 2, 3))
    return [src, "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"zeroed_field_compare.variants": args}
