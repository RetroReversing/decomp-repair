"""Generators for loop_index_inline_repairs: m2c's masked loop index carried in a variable, and `temp_ = e;` temporaries in a do loop."""
from .common import mutate

SOURCE = '''void f(s32 limit) {
    s32 temp_a1;
    s32 var_s0;
    s32 var_v1;
    u8 *temp_v1;

    var_s0 = 0;
    if (count != 0) {
        var_v1 = 0 & 0xFFFF;
        do {
            temp_a1 = var_v1 * 0x68;
            temp_v1 = temp_a1 + base;
            if (M2C_FIELD(temp_v1, u8 *, 0x61) != 0) {
                M2C_FIELD(temp_a1 + base, u8 *, 0x60) = 1;
            }
            var_s0 += 1;
            var_v1 = var_s0 & 0xFFFF;
        } while ((u32) (var_s0 & 0xFFFF) < count);
    }
}
'''
EDITS = [("0 & 0xFFFF", "0"), ("0 & 0xFFFF", "(1 << 4) & 0xFFFF"), ("0 & 0xFFFF", "0 & 0xFF"), ("0 & 0xFFFF", "~0 & 3"), ("0 & 0xFFFF", "2 ** 3"), ("0 & 0xFFFF", "1 < 2 < 3"),
         ("0 & 0xFFFF", "1 << -1"), ("0 & 0xFFFF", "010"), ("0 & 0xFFFF", "()"), ("0 & 0xFFFF", "0 & 0xFFFF & 0"), ("0 & 0xFFFF", "- -0"), ("var_s0 & 0xFFFF;", "var_s0 + 1;"),
         ("var_s0 & 0xFFFF;", "var_s0 & 0xFFFF ^ 0;"), ("var_s0 & 0xFFFF;", "var_s0;"), ("var_s0 = 0;", "var_s0 = 0x10;"), ("var_s0 = 0;", "var_s0 = 0;\n    var_s0 = 1;"),
         ("var_s0 = 0;", "var_s0 = 010;"), ("var_s0 = 0;", "var_s0 = 0;\n    var_x = 3;"), ("temp_a1 = var_v1 * 0x68;", "temp_a1 = var_v1 * 0x68 + g();"), ("temp_a1 = var_v1 * 0x68;", "temp_a1 = temp_a1 + 1;"),
         ("temp_v1 = temp_a1 + base;", "temp_v1 = temp_a1 + base;\n            base = 3;"), ("temp_v1 = temp_a1 + base;", "temp_v1 = temp_a1;"), ("0x60) = 1;", "0x60) = temp_a1;"),
         ("            var_s0 += 1;\n", "            var_s0 += 1;\n            use(temp_a1);\n"), ("            var_s0 += 1;\n", "            var_s0 += 1;\n            var_q = var_v1;\n"),
         ("    s32 var_v1;\n", "    s32 var_v1;\n    s32 var_v1;\n"), ("    s32 var_v1;\n", ""), ("    s32 temp_a1;\n", ""), ("        } while", "        } while (0); do { x = 1; } while"), ("do {", "do { { "),
         ("        } while ((u32) (var_s0 & 0xFFFF) < count);", "        } while (var_v1 < 3); var_v1 = 2;"), ("        } while ((u32) (var_s0 & 0xFFFF) < count);", "        } while (temp_a1);"),
         ("count != 0", "var_v1 != 0"), ("        var_v1 = 0 & 0xFFFF;\n", "        var_v1 = 0 & 0xFFFF;\n        use(var_v1);\n"), ("0x68", "0x68 << 1"), ("0x68", "3 > 2"),
         ("var_s0 += 1;\n            var_v1 = var_s0 & 0xFFFF;", "var_v1 = var_s0 & 0xFFFF;\n            var_s0 += 1;"), ("void f", "void h")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 0, 1, 1, 2, 3)), "f" if rng.random() < .96 else "zz"]


FUNCTIONS = {"loop_index_inline_repairs.variants": args}
