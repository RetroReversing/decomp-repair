"""Combine a bounded record index with a real staged coordinate address.

A 32-bit MIPS O1 draw call kept a masked 16-bit object index in a wider local.
Narrowing that local alone tied, and reusing an existing scalar for the first
coordinate address alone regressed. Offering both changes together improved
an app diagnostic from 340 to 320. The address cast and scopes are matching
scaffolding; both locals are used by the original computations.
"""
import re

from .csource import _blank
from .integer_repair_support import IDENT, edit
from .reuse_coordinate_address import variants as address_variants

FAMILY = 'narrow_coordinate_record'


def variants(source, name, header='', flags=None):
    result = []
    pattern = re.compile(
        rf'\bu32\s+(?P<offset>__repair_coordinate_record_offset)\s*,\s*'
        rf'(?P<index>__repair_coordinate_record_index)\s*;\s*(?P=index)\s*=\s*'
        rf'(?P<arg>{IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*;\s*do\s*\{{\s*'
        rf'(?P=offset)\s*=\s*(?P=index)\s*\*\s*sizeof\s*\(\s*(?P<record>{IDENT})\s*\)\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;')
    for _, child in address_variants(source, name, header, flags):
        clean = _blank(child)
        for m in pattern.finditer(clean):
            # The index is narrowed only when all of its uses are this masked
            # assignment and the unsigned product; no later promotion changes.
            if len(re.findall(rf'\b{re.escape(m["index"])}\b', clean)) != 3:
                continue
            replacement = (f'u32 {m["offset"]}; u16 {m["index"]}; {m["index"]} = {m["arg"]}; '
                           f'do {{ {m["offset"]} = (u32){m["index"]} * sizeof({m["record"]}); }} while (0);')
            result.append((FAMILY, edit(child, [(m.start(), m.end(), replacement)])))
    return result[:6]


REPAIR = {'families': (FAMILY,), 'variants': variants, 'needs': ('source', 'name', 'header', 'flags'),
          'archs': ('mips',)}
