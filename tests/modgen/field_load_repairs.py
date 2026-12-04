"""Generators for field_load_repairs.variants: shared with target_local_repairs (the C with `if` conditions of explicit field loads and
the MIPS listing whose adjacent `lw` pairs rank them)."""
from .target_local_repairs import field_args

FUNCTIONS = {"field_load_repairs.variants": field_args}
