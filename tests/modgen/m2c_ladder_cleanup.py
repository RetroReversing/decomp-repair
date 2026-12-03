"""Generators for m2c_ladder_cleanup: the character-conversion ladder of the module's own test, edited."""
from . import common

SOURCE = common.test_constants("m2c_ladder_cleanup")["SOURCE"]
EDITS = [("    return arg2;", "    *var_a3 = 0;\n    return arg2;"), ("    u8 temp_v1;", "    s32 temp_v1;"), ("    u8 temp_v1;", "    unsigned char temp_v1;"),
         ("case 0x0:", "default:"), ("*var_a3 = 0;\n                    break;\n", "*var_a3 = 0;\n                    break;\n                default:\n                    *var_a3 = 0x20;\n                    break;\n"),
         ("goto block_3;", "goto block_4;"), ("block_3:\n", "block_3:\n"), ("(temp_v1 - 0x10)", "(temp_v1 - 16)"), ("0xAU", "10U"), ("0xAU", "0x1U"),
         ("0xAU", "0xF0U"), ("(temp_v1 - 0x10)", "(temp_v1 - 010)"), ("(temp_v1 - 0x10)", "(temp_v1 - 0)"), ("0x10) & 0xFF) < 0xAU", "0x10) & 0xFF) < 0xAU && x"),
         ("var_t1 += 1;", "var_t1 += 2;"), ("var_t1 = 0;", "var_t1 = 1;"), ("    s32 var_t1;\n", "    s32 var_t1;\n    s32 var_t2;\n"), ("var_a3 += 1;", "var_a3 += 1;\n            g(var_a3);"),
         ("*var_a0;\n", "*var_a0 + *var_a0;\n"), ("    s8 *var_a3;\n", "    s8 *var_a3;\n    s8 var_a3x;\n"), ("var_a0 = arg0;", "var_a0 = arg0; arg0 = 0;"),
         ("                *var_a3 = 0x20;\n", "                *var_a3 = 0x20;\n                g();\n"), ("                *var_a3 = 0x20;\n", "                s32 q = 1;\n                *var_a3 = 0x20;\n"),
         ("                    break;\n                case 0x0:", "                case 0x0:"), ("case 0x38:", "case 0x38: case 0x39:"), ("(temp_v1 != 0) || ", ""),
         ("} else {\n                *var_a3 = 0x20;\n            }", "} else {\n                return arg2;\n            }"), ("do {", "while (1) {"), ("} while (var_t1 < arg1);", "}"),
         ("goto block_3;", "if (a) goto block_3;"), ("            if (temp_v1 >= 0x42U) {\n                goto block_3;\n            }\n", ""),
         ("(u32) ((temp_v1 - 0x10) & 0xFF) < 0xAU", "(u32) (temp_v1 - 0x10) < 0xAU"), ("0xFF)", "0xff)"), ("s8 *convert", "void convert"),
         ("            var_a3 += 1;\n            var_t1 += 1;\n            var_a0 += 1;", "            var_t1 += 1;\n            var_a3 += 1;\n            var_a0 += 1;"),
         ("            var_a3 += 1;\n            var_t1 += 1;\n            var_a0 += 1;", "            var_a3 += 1;\n            var_a0 += 1;\n            var_t1 += 1;"),
         ("temp_v1 = *var_a0;", "temp_v1 = *var_a0; temp_v1 = *var_a3;"), ("*var_a3 = temp_v1 + 0x20;", "*var_a3 = temp_v1 + 0x20; *var_a0 = 0;")]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .05:
        src = src.replace("\n", "\r\n")
    return [src, rng.choice(["convert"] * 14 + ["missing"])]


FUNCTIONS = {"m2c_ladder_cleanup.variants": args}
