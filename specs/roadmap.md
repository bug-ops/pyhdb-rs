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

# Roadmap: public issues by capability

State as of release 0.7.0 (#448).

The issue tracker is authoritative for scope, priority and acceptance. Tick an item only when its fix is merged and verified.

## Phase 1: crashes and silent data errors (P0)

- [x] #260 parameterized execution aborts the process ([[005-python-dbapi/spec|005]])
- [x] #261 release outside the runtime aborts ([[005-python-dbapi/spec|005]], [[006-python-async-and-pool/spec|006]])
- [x] #262 truncated Arrow results ([[005-python-dbapi/spec|005]])
- [x] #263 FIXED decimals ([[004-arrow-conversion/spec|004]])
- [x] #264 DML and DDL raise after applying ([[005-python-dbapi/spec|005]])
- [x] #246 MCP TLS panic ([[008-mcp-server-runtime/spec|008]])
- [x] #390, #391 `DECIMAL` parameter corruption and missing range checks ([[005-python-dbapi/spec|005]], [[007-mcp-tools-and-guardrails/spec|007]])

## Phase 2: P1

- [x] #314 HANA stand-in in CI
- [x] #265, #294 ([[005-python-dbapi/spec|005]])
- [x] #316, #317 ([[004-arrow-conversion/spec|004]])
- [x] #247 post-quantum TLS ([[nfr]]; remainder: #397, #353)
- [x] #319, #325, #340 ([[004-arrow-conversion/spec|004]], [[005-python-dbapi/spec|005]], [[006-python-async-and-pool/spec|006]])
- [x] #256, #290 ([[008-mcp-server-runtime/spec|008]])
- [x] #278, then #279; #280, #281 ([[007-mcp-tools-and-guardrails/spec|007]])
- [x] #365 ([[005-python-dbapi/spec|005]])
- [x] Python: #387 ([[005-python-dbapi/spec|005]])
- [x] MCP: #392 ([[007-mcp-tools-and-guardrails/spec|007]])

## Phase 3: P2

- [x] Arrow: #299, #300, #318
- [x] Fixed earlier: #254, #258, #266, #293, #295
- [x] Python: #252, #274, #296, #302, #303, #304, #306, #320, #326, #328, #329, #341, #342
- [x] MCP tools: #253, #257, #282, #284, #285, #301
- [x] MCP runtime: #249, #250, #283, #287, #305, #312, #322, #327, #330
- [x] Features: #267 ([[001-async-cursor-parameter-binding/tasks|001]]), #269 ([[003-mcp-view-and-schema-discovery/tasks|003]])
- [x] Project: #239, #251
- [x] Project, verified by CI on pull requests: #334, #339
- [x] Project: #324 (auto-merge ran on the Dependabot updates #409 and #415)
- [x] Pool: #343, #345 ([[006-python-async-and-pool/spec|006]])
- [x] Python: #373 ([[005-python-dbapi/spec|005]])
- [x] Python: #379 ([[005-python-dbapi/spec|005]])
- [x] MCP: #248 ([[008-mcp-server-runtime/spec|008]]; remainder: #398)
- [ ] Open: #268 ([[002-hana-vector-types-support/tasks|002]])

## Phase 4: P3 and P4

- [x] Arrow: #259, #313
- [x] Python: #297, #298, #307, #321, #331, #332, #337, #338
- [x] MCP: #255, #270, #271, #272, #286, #288, #289, #291, #292, #333
- [x] Project: #231, #240, #276, #308, #309, #310, #311
- [x] Arrow: #347, #348, #349, #351, #362, #363
- [x] Python: #273, #344
- [x] MCP: #346, #350, #356, #357
- [x] Project: #184, #275, #361
- [x] Arrow: #368, #370
- [x] Python: #367, #371, #372
- [x] MCP: #366
- [x] Project: #369
- [x] Python: #377, #380, #381 ([[005-python-dbapi/spec|005]])
- [x] MCP: #375, #376, #378 ([[007-mcp-tools-and-guardrails/spec|007]])
- [ ] Arrow: #183
- [x] Python: #384, #385, #388 ([[005-python-dbapi/spec|005]])
- [x] MCP: #383, #386 ([[007-mcp-tools-and-guardrails/spec|007]])
- [x] Python: #335 ([[005-python-dbapi/spec|005]]; remainder: #397)
- [ ] Python: #352, #353
- [x] MCP: #393 ([[008-mcp-server-runtime/spec|008]])
- [x] MCP: #398, #399, #400, #401, #402, #403 ([[008-mcp-server-runtime/spec|008]])
- [x] MCP: #404 (canary test; upstream report: #439)
- [ ] TLS: #397 ([[nfr]])
- [x] Project: #395 (done in the untracked local `CLAUDE.md`)
- [ ] Arrow: #394 ([[004-arrow-conversion/spec|004]])
- [ ] Project: #238, #354, #355

## Shipped in 0.7.0 after the phases above

- [x] Arrow: #406 ([[004-arrow-conversion/spec|004]]), #416
- [x] Formal: #411, #417 ([[009-formal-numeric-kernels/spec|009]]), #420, #425, #427
- [x] Python: #419 ([[005-python-dbapi/spec|005]]), #426, #434
- [x] Python 3.15 and free-threading: #424, #430, #431, #432, #433, #438 ([[010-python-315-free-threaded/spec|010]])
- [x] MCP: #423, #429, #440, #441 ([[008-mcp-server-runtime/spec|008]])
- [x] Project: #407, #410, #412, #435, #436, #437, #442, #444, #445

## Open after 0.7.0

- [ ] MCP: #422, #447 ([[008-mcp-server-runtime/spec|008]])
- [ ] MCP: #439
- [ ] Python: #443 ([[010-python-315-free-threaded/spec|010]])
- [ ] Formal: #418, L3 for three kernels ([[009-formal-numeric-kernels/spec|009]])

## See Also

- [[MOC-specs]]
