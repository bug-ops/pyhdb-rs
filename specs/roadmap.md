---
aliases:
  - Remediation Roadmap
tags:
  - sdd
  - tasks
created: 2026-12-07
status: draft
related:
  - "[[nfr]]"
  - "[[MOC-specs]]"
---

# Roadmap: open public issues by capability

The issue tracker is authoritative for scope, priority and acceptance. Tick an item only when its fix is merged and verified.

## Phase 1: crashes and silent data errors (P0)

- [x] #260 parameterized execution aborts the process ([[005-python-dbapi/spec|005]])
- [x] #261 release outside the runtime aborts ([[005-python-dbapi/spec|005]], [[006-python-async-and-pool/spec|006]])
- [x] #262 truncated Arrow results ([[005-python-dbapi/spec|005]])
- [x] #263 FIXED decimals ([[004-arrow-conversion/spec|004]])
- [x] #264 DML and DDL raise after applying ([[005-python-dbapi/spec|005]])
- [x] #246 MCP TLS panic ([[008-mcp-server-runtime/spec|008]])

## Phase 2: P1

- [x] #314 HANA stand-in in CI (remainder: #327)
- [x] #265, #294 ([[005-python-dbapi/spec|005]])
- [x] #316, #317 ([[004-arrow-conversion/spec|004]])
- [x] #247 post-quantum TLS ([[nfr]]; remainder: #322, #335)
- [ ] #319, #325 ([[004-arrow-conversion/spec|004]], [[005-python-dbapi/spec|005]])
- [x] #256, #290 ([[008-mcp-server-runtime/spec|008]])
- [x] #278, then #279; #280, #281 ([[007-mcp-tools-and-guardrails/spec|007]])

## Phase 3: P2

- [ ] Arrow: #299, #300, #318
- [x] Fixed: #254, #258, #266, #293, #295
- [ ] Python: #252, #274, #296, #302, #303, #304, #306, #320, #326, #328, #329
- [ ] MCP tools: #253, #257, #282, #284, #285, #301
- [ ] MCP runtime: #248, #249, #250, #283, #287, #305, #312, #322, #327, #330
- [ ] Features: #267 ([[001-async-cursor-parameter-binding/tasks|001]]), #268 ([[002-hana-vector-types-support/tasks|002]]), #269 ([[003-mcp-view-and-schema-discovery/tasks|003]])
- [ ] Project: #239, #251, #324, #334

## Phase 4: P3 and P4

- [ ] Arrow: #259, #313, #183
- [ ] Python: #273, #297, #298, #307, #321, #331, #332, #335, #337
- [ ] MCP: #255, #270, #271, #272, #286, #288, #289, #291, #292, #333
- [ ] Project: #184, #231, #238, #240, #275, #276, #308, #309, #310, #311

## See Also

- [[MOC-specs]]
