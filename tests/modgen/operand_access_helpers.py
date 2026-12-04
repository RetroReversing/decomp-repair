"""Generators for operand_access_helpers (tests/module_diff.py): the module's own test handler (m2c's ladders for two operand reads, a clamp
and a flagged store) with random renames, literal spellings, deleted or reshaped parts (the carrier, the second read, the write half, the
clamp) and single mutations that make each rule decline or take its other branch."""

M2C = """s32 store_slot(void *, s32, s16);
extern s16 slot_table;
s32 run_op(void *arg0, void *arg1, s32 arg2)
{
  s32 value;
  s32 temp_v0_2;
  s32 temp_v0_4;
  s32 var_a2;
  s16 __repair_saved_narrow;
  s32 var_s1;
  u32 temp_v0_3;
  unsigned char temp_v1;
  u32 temp_v1_2;
  u32 temp_v1_3;
  u32 temp_v1_4;
  u32 temp_v1_5;
  u32 temp_v1_6;
  u32 temp_v1_7;
  u32 var_a0;
  unsigned char var_v1;
  temp_v1 = *((u32 *) (((char *) arg1) + 4));
  if ((*((u8 *) (((char *) arg1) + 0))) != 0)
  {
    var_s1 = fetch_slot(arg0, temp_v1 & 0xFF);
  }
  else
  {
    temp_v1_2 = temp_v1 & 0x1F;
    
    if (temp_v1_2 < 0x10U)
    {
      value = (s32) (*((s16 *) (((char *) ((temp_v1_2 * 2) + arg0)) + 0x180)));
    }
    else
    {
      value = (s32) (*((s16 *)((char *)&slot_table + temp_v1_2 * 2)));
    }
    var_s1 = value;
  }
  var_v1 = arg2 & 0xFF;
  if (var_v1 == 4)
  {
    var_a0 = ((u32) (*((u32 *) (((char *) arg1) + 4)))) >> 8;
  }
  else
  {
    temp_v1_3 = *((u32 *) (((char *) arg1) + 4));
    temp_v1_4 = temp_v1_3 >> 0x10;
    if ((temp_v1_3 >> 8) & 0xFF)
    {
      var_a0 = fetch_slot(arg0, temp_v1_4 & 0xFF);
    }
    else
    {
      temp_v0_3 = temp_v1_4 & 0x1F;
      temp_v0_2 = temp_v0_3 * 2;
      if (((temp_v0_3 + 1) - 1) <= (0x10U - 1))
      {
        var_a0 = (u32) (*((s16 *) (((char *) (temp_v0_2 + arg0)) + 0x180)));
      }
      else
      {
        var_a0 = (u32) (*((s16 *)((char *)&slot_table + temp_v0_2)));
      }
    }
    var_v1 = arg2 & 0xFF;
  }
  switch ((u32)((short) var_v1))
  {
    case 0:

    case 4:
      temp_v0_4 = ((s16) var_s1) + ((s16) var_a0);
      break;

    case 1:
      temp_v0_4 = ((s16) var_s1) - ((s16) var_a0);
      break;

    case 2:
      temp_v0_4 = ((s16) var_s1) * ((s16) var_a0);
      break;

    case 3:
      if (((s16) var_a0) != 0)
    {
      temp_v0_4 = ((s16) var_s1) / ((s16) var_a0);
    }
    else
    {
      temp_v0_4 = 0;
    }
      break;

  }

  temp_v0_3 = *((u32 *) (((char *) arg1) + 0));
  temp_v1_6 = temp_v0_3 >> 0x10;
  if (temp_v0_4 < (-0x8000))
  {
    {
      var_a2 = -0x8000; __repair_saved_narrow = (s16) var_a2;
    }
  }
  else
  {
    {
      var_a2 = 0x7FFF; __repair_saved_narrow = (s16) var_a2;
    }
    if (temp_v0_4 <= 0x7FFF)
    {
      __repair_saved_narrow = temp_v0_4;
    }
  }
  if ((temp_v0_3 >> 8) & 0xFF)
  {
    store_slot(arg0, temp_v1_6 & 0xFF, (s16) __repair_saved_narrow);
    return 0;
  }
  temp_v1_6 &= 0x1F;
  temp_v0_4 = temp_v1_6 * 2;
  if (temp_v1_6 < 0x10U)
  {
    *((s16 *) (((char *) (temp_v0_4 + arg0)) + 0x180)) = (s16) __repair_saved_narrow;
  }
  else
  {
    *((s16 *) (((u8 *) (&slot_table)) + temp_v0_4)) = (s16) __repair_saved_narrow;
  }
  return 0;
}
"""

SWAPS = [
    ("0x1F", "31"), ("0x10U", "16"), ("0x180", "384"), ("var_s1", "acc"), ("temp_v1_3", "tmpw"), ("value", "got"), ("fetch_slot", "get_slot"),
    ("0x7FFF", "32767"), ("(-0x8000)", "(-32768)"), ("s16 __repair_saved_narrow;", "s32 __repair_saved_narrow;"), ("unsigned char var_v1;", "u8 var_v1;"),
    ("var_v1 = arg2 & 0xFF;", "var_v1 = arg2 & 0x7F;"), ("goto", "goto"), ("return 0;\n  }\n  temp_v1_6", "return 1;\n  }\n  temp_v1_6"),
    ("temp_v0_3 * 2", "temp_v0_3 * 3"), ("((temp_v0_3 + 1) - 1) <= (0x10U - 1)", "temp_v0_3 < 0x10U"), ("& 0xFF)", "& 0xFE)"),
    ("if (temp_v0_4 <= 0x7FFF)", "if (temp_v0_4 <= 0x7FFE)"), ("(s16) __repair_saved_narrow", "__repair_saved_narrow"), ("void *arg0", "u32 *arg0"),
    ("temp_v1_2 < 0x10U", "temp_v1_2 < 0x12U"), ("else\n  {\n    temp_v1_3 =", "else if (arg2)\n  {\n    temp_v1_3 ="), ("slot_table", "slot_table2"),
    ("s32 value;", "s32 value;\n  s32 sel;"), ("temp_v1_6 &= 0x1F;", "temp_v1_6 &= 0x1E;"), ("return 0;", "return 0; goto done;"),
    ("unsigned char temp_v1;", "unsigned char temp_v1;\n  u8 idx;"), ("var_s1 = value;", "var_s1 = value + 1;"), ("s32 run_op(", "static s32 run_op("),
    ("(u32)((short) var_v1)", "(u32)((short) var_v1)"), ("var_a0 = ((u32)", "var_a0 = ((s32)"), ("{\n    store_slot", "{\n    asm(\"nop\"); store_slot"),
]


def variants(rng):
    src = M2C
    for _ in range(rng.choice([0, 0, 1, 1, 2, 3])):
        old, new = rng.choice(SWAPS)
        src = src.replace(old, new, 1)
    if rng.random() < .1:
        src = src.replace("static __inline__", "")
    if rng.random() < .05:
        src = "static __inline__ s32 read_operand(void);\n" + src
    name = "run_op" if rng.random() > .04 else "nope"
    return [src, name]


FUNCTIONS = {"operand_access_helpers.variants": variants}
