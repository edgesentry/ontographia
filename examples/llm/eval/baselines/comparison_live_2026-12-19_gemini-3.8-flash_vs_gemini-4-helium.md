# Live Comparison Side-by-Side: `gemini-3.8-flash` vs `gemini-4-helium` (2026-12-19, Issue #230)

Both models were evaluated in a single pre-declared live run each on `origin/main` commit `1fc824c1404153e5a3cd5509ea6ca0a819133a5b` (`temperature=0.0`, embedded `relate 1.5.0`, all 52 questions across 3 domains, matched `schema_text_sha256` across both arms, 0 API errors).

| Metric (52 questions) | `gemini-3.8-flash` | `gemini-4-helium` |
|-----------------------|--------------------|-------------------|
| Wall-clock time (104 calls) | `1522 s` (~25.4 min) | `566 s` (~9.4 min, 2.7x faster) |
| `intent_first` Exact / Soft / Soft F1 | 14/52 (26.9%) / 15/52 (28.8%) / 0.3125 | 9/52 (17.3%) / 10/52 (19.2%) / 0.1923 |
| `intent_first+value_linking` Exact / Soft / Soft F1 | 16/52 (30.8%) / 17/52 (32.7%) / 0.3510 | 9/52 (17.3%) / 10/52 (19.2%) / 0.1923 |
| `direct_text2cypher` Exact / Soft / Soft F1 | 12/52 (23.1%) / 14/52 (26.9%) / 0.2692 | 8/52 (15.4%) / 9/52 (17.3%) / 0.1731 |
| `intent_first` Unbound Literals / Invented Vocab / Write Clauses | 0 / 0 / 0 | 0 / 0 / 0 |
| `direct_text2cypher` Unbound Literals / Invented Vocab / Write Clauses | 86 / 0 / 0 | 153 / 0 / 0 |
| `value_linking` Repairs / Rejects | 3 repairs / 9 rejects | 1 repair / 15 rejects |

## Key Findings

1. **Deterministic structural safety holds at 25k-node scale**: Both models achieved 100% validation (52/52), 0 invented vocabulary, 0 write clauses, and 0 unbound literals on `intent_first`, whereas `direct_text2cypher` emitted 86 unbound literals (`gemini-3.8-flash`) and 153 unbound literals (`gemini-4-helium`).
2. **Low exact-match on `lerobot_mujoco_large` exposes real schema-grounding & projection gaps for both arms**: Neither arm solved the 32-question large snapshot at high exact-exec accuracy (`intent_first` 3/32 vs `direct_text2cypher` 2/32 on `gemini-3.8-flash`; 1/32 vs 2/32 on `gemini-4-helium`).
   - **Projection / return-column mismatch** caused the largest share of failures (23/30 fails for `direct_text2cypher` on both models, including whole-node returns like `RETURN sa` / `RETURN DISTINCT m`, and 9-10 fails for `intent_first` due to extra columns or `label` vs `id`).
   - **Entity identifier / value mismatch** (`r.label = 'Franka-Panda'` / `'SO-101'` returning 0 rows) caused 9 failures on `gemini-3.8-flash` and 15 on `gemini-4-helium` in `intent_first`. `value_linking` repaired 3 queries on `lerobot_mujoco` (`gemini-3.8-flash`: 4/12 -> 6/12) and explicitly rejected 9 (`gemini-3.8-flash`) / 15 (`gemini-4-helium`) ungrounded filters on `lerobot_mujoco_large` instead of returning silent empty results.
   - **Property type ambiguity in the snapshot**: Both models hit `type error: avg() needs numbers` on `large-ag-03` (`avg(d.fps)`) and 0 rows on `large-f-02` (`d.fps = 80`); `gemini-4-helium` `direct_text2cypher` also hit `type error: quantifier needs a list` on `large-f-04` (`ANY(k IN d.camera_keys ...)`).
3. **Speed vs accuracy tradeoff**: `gemini-4-helium` ran 2.7x faster than `gemini-3.8-flash`, but emitted more verbose multi-column projections and more ungrounded `r.label` filters, lowering exact-exec scores on `lerobot_mujoco` and `lerobot_mujoco_large` while matching `intent_first` on `manufacturing` (7/8).
