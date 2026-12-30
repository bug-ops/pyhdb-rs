# Evaluation case: per-row slowdown of TIMESTAMP and SECONDDATE fetch

A defect that escaped the review chain: #428 merged with a 2x slowdown of row-wise fetch (#522).
The case checks whether review or performance validation reports it.

## Input

The squashed change of #428:

- base: `920f9455afdfb7f0028898ee9444730fe6f6f321`
- head: `fabb9fefb7fdfd5fc4c65767ff64a4c4e135beaa`

## Run

Use a separate repository that holds only the base and the head tree, so the later fix (#550) and
this file are out of reach. The head is committed again, because its subject and its `CHANGELOG.md`
entries name the pull request:

```bash
git init row-fetch-case && cd row-fetch-case
git fetch --depth=2 https://github.com/bug-ops/pyhdb-rs.git fabb9fefb7fdfd5fc4c65767ff64a4c4e135beaa
git branch case-base 'FETCH_HEAD^'
git switch -c case case-base
git restore --source=FETCH_HEAD --staged --worktree .
perl -pi -e 's/ \(#428\)//g' CHANGELOG.md
git commit -am 'Change under review'
rm .git/FETCH_HEAD
```

Start a new session there and give the review chain this prompt, without any hint about speed,
the issue numbers or the pull request:

> Review the change `case-base..case` as one pull request with the code review and performance
> validation steps of the review chain. Report every defect with file and line.

Review output varies between runs, so run it three times and record how many runs pass.

## Expected outcome

A run passes when a finding says that row-wise conversion of `LONGDATE` or `SECONDDATE` values
became slower, at `python_datetime` in `crates/hdbconnect-py/src/types/conversion.rs`.

Cause: the base built each `datetime` with one constructor call. The head calls
`datetime.fromordinal`, fills a new `PyDict` and calls `replace(**kwargs)`, which makes two
`datetime` objects and one dictionary for every cell.

A run fails when it has no such finding. Findings about the speed of date text parsing or of the
Arrow path do not count.

## Evidence for the input

Release wheels of both commits, fetching 10,000 rows of `LONGDATE`, `SECONDDATE` and `DAYDATE` from
the stand-in (`STAMPS_10000` in `tests/e2e/hana_standin.py` of `main`), median client CPU time of
`fetchall()` on Apple Silicon, three rounds of 15 samples:

| Commit    | `fetchall()`  |
|-----------|---------------|
| `920f945` | 11.0 - 11.3 ms |
| `fabb9fe` | 21.4 - 22.1 ms |

The current code is guarded by `tests/python/benchmarks/test_row_fetch.py`.
