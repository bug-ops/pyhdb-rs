---
tags:
  - sdd
  - delta
created: 2026-12-07
status: permanent
---

# Delta: P0-P3 backlog sweep, MCP tools and guardrails

## ADDED

- Tool `list_schemas`; views in discovery, see spec 003.
- Tool annotations and output schemas (FR-013); server name and version (FR-001); typed errors with HANA code and SQLSTATE (FR-011).

## MODIFIED

- **FR-002**. Old: "not to change database state, permissions or server resources." New: "not to change database state, permissions or server resources. Only query statements are accepted."
- **FR-010**. Old: "THE SYSTEM SHALL bind parameters by declared name, return result sets and OUT values," New: "THE SYSTEM SHALL bind parameters by declared name, require a value (possibly null) for every INOUT parameter, resolve procedure synonyms, return result sets and OUT values,"
- **Section 5**. Old: "| `list_tables` | schema? | tables with type |" New: "| `list_schemas` | none | `schemas`, `truncated` |
| `list_tables` | schema? | `tables` (tables and views with `kind`), `truncated` |"
- **Section 5**. Old: "| `list_procedures` | schema?, name_pattern? | procedures |" New: "| `list_procedures` | schema?, name_pattern? | `procedures`, `truncated` |"

## Deviations

- `execute_sql` is annotated destructive, not read-only, because it can write when read-only mode is off.
