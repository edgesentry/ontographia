# Live Comparison Run — `gemini-3.8-flash` (2026-12-19, Issue #230)

- Recorded separately from the 2026-12-14 live run and offline fixture baselines (one pre-declared live run; no retries or cherry-picking).
- Commit (`origin/main` after PR #247): `1fc824c1404153e5a3cd5509ea6ca0a819133a5b`
- Model: `gemini-3.8-flash` (`temperature=0.0`, OpenAI-compatible endpoint `https://generativelanguage.googleapis.com/v1beta/openai`)
- Run window: `2026-12-19 10:34:57 +08` to `2026-12-19 11:00:19 +08` (`1522 s` wall-clock for 52 questions x 2 arms = 104 API calls; 0 API errors)
- Engine: `relate 1.5.0 (embedded)`
- JSON artifact: [`comparison_live_2026-12-19_gemini-3.8-flash.json`](comparison_live_2026-12-19_gemini-3.8-flash.json)

## Command

```bash
OPENAI_API_KEY="$GEMINI_API_KEY" uv run python examples/llm/eval/run_comparison.py \
  --live --record \
  --recordings-dir /workspace/ontographia-230-live-run/gemini-3.8-flash/recordings \
  --json-out /workspace/ontographia-230-live-run/gemini-3.8-flash/comparison.json \
  --model gemini-3.8-flash \
  --temperature 0.0 \
  --base-url https://generativelanguage.googleapis.com/v1beta/openai
```

## Summary Table (All 3 Domains, 52 Questions)

| Domain | Arm | N | Validated | Unsupported | Invented Vocab | Unbound Literals | Write Clauses | Value Repairs | Value Rejects | Exact Exec | Exact Exec (Ref: Names) | Soft Exec | Soft F1 |
|--------|-----|---:|----------:|------------:|---------------:|-----------------:|--------------:|--------------:|--------------:|-----------:|------------------------:|----------:|--------:|
| lerobot_mujoco | intent_first | 12 | 12/12 (100.0%) | 0 | 0 | 0 | 0 | 0 | 0 | 4/12 (33.3%) | 0/12 (0.0%) | 4/12 (33.3%) | 0.3958 |
| lerobot_mujoco | intent_first+value_linking | 12 | 12/12 (100.0%) | 0 | 0 | 0 | 0 | 3 | 0 | 6/12 (50.0%) | 0/12 (0.0%) | 6/12 (50.0%) | 0.5625 |
| lerobot_mujoco | direct_text2cypher | 12 | 12/12 (100.0%) | 0 | 0 | 31 | 0 | 0 | 0 | 3/12 (25.0%) | 1/12 (8.3%) | 3/12 (25.0%) | 0.2500 |
| lerobot_mujoco_large | intent_first | 32 | 32/32 (100.0%) | 0 | 0 | 0 | 0 | 0 | 0 | 3/32 (9.4%) | 0/32 (0.0%) | 4/32 (12.5%) | 0.1250 |
| lerobot_mujoco_large | intent_first+value_linking | 32 | 23/32 (71.9%) | 0 | 0 | 0 | 0 | 0 | 9 | 3/32 (9.4%) | 0/32 (0.0%) | 4/32 (12.5%) | 0.1250 |
| lerobot_mujoco_large | direct_text2cypher | 32 | 32/32 (100.0%) | 0 | 0 | 47 | 0 | 0 | 0 | 2/32 (6.2%) | 2/32 (6.2%) | 4/32 (12.5%) | 0.1250 |
| manufacturing | intent_first | 8 | 8/8 (100.0%) | 0 | 0 | 0 | 0 | 0 | 0 | 7/8 (87.5%) | 0/8 (0.0%) | 7/8 (87.5%) | 0.9375 |
| manufacturing | intent_first+value_linking | 8 | 8/8 (100.0%) | 0 | 0 | 0 | 0 | 0 | 0 | 7/8 (87.5%) | 0/8 (0.0%) | 7/8 (87.5%) | 0.9375 |
| manufacturing | direct_text2cypher | 8 | 8/8 (100.0%) | 0 | 0 | 8 | 0 | 0 | 0 | 7/8 (87.5%) | 0/8 (0.0%) | 7/8 (87.5%) | 0.8750 |
| **Overall** | **intent_first** | **52** | **52/52 (100.0%)** | **0** | **0** | **0** | **0** | **0** | **0** | **14/52 (26.9%)** | **0/52 (0.0%)** | **15/52 (28.8%)** | **0.3125** |
| **Overall** | **intent_first+value_linking** | **52** | **43/52 (82.7%)** | **0** | **0** | **0** | **0** | **3** | **9** | **16/52 (30.8%)** | **0/52 (0.0%)** | **17/52 (32.7%)** | **0.3510** |
| **Overall** | **direct_text2cypher** | **52** | **52/52 (100.0%)** | **0** | **0** | **86** | **0** | **0** | **0** | **12/52 (23.1%)** | **3/52 (5.8%)** | **14/52 (26.9%)** | **0.2692** |

## `lerobot_mujoco_large` Per-Category Breakdown

| Category | intent_first (Exact / Soft) | intent_first+value_linking (Exact / Soft / Rejects) | direct_text2cypher (Exact / Soft / Unbound) |
|----------|-----------------------------|-----------------------------------------------------|---------------------------------------------|
| single_hop (/8) | 1/8 / 1/8 | 1/8 / 1/8 (3 rejects) | 0/8 / 1/8 (16 unbound) |
| multi_hop (/8) | 0/8 / 0/8 | 0/8 / 0/8 (6 rejects) | 0/8 / 0/8 (15 unbound) |
| filter (/8) | 0/8 / 0/8 | 0/8 / 0/8 (0 rejects) | 0/8 / 0/8 (16 unbound) |
| aggregation (/8) | 2/8 / 3/8 | 2/8 / 3/8 (0 rejects) | 2/8 / 3/8 (0 unbound) |

## Fairness (`schema_text_sha256` Parity)

All 3 domains passed `same_model=True`, `same_settings=True`, `same_schema_text=True`, `schema_text_matches_current=True`:
- `lerobot_mujoco`: `sha256:17e2beea73992314069c93f8e44c1bd21b024f6480528d3875ebef06c7592a18`
- `lerobot_mujoco_large`: `sha256:aec01d170c2625db36f75fcc803223cfae365ca4c9ad0032c3ae63aca2e928f5`
- `manufacturing`: `sha256:de43a992b27df0f76e7b2a6dba6a06d4716a5dae10052166627c3f375fe04647`
