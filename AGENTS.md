# JSON exports

Project and mixer-state JSON exports use kebab-case for schema field names and
enum names, including nested structures. Preserve user text and identifiers.

Omit empty fields: absent options, empty strings, empty lists, and empty maps.
Import must supply the corresponding defaults for omitted fields. Preserve
meaningful `false` and `0` values, and preserve positional entries in arrays
where removing an entry would change the data's meaning. Preserve the distinction
between unselected sections and selected empty sections with explicit metadata,
so a compact export still restores the same state.

Verify the exported JSON itself and its export/import round trip when changing
either format.

Use the current export schema without compatibility aliases for earlier field
spellings.
