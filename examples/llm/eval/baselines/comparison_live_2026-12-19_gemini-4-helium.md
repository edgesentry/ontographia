# Live Comparison Run — `gemini-4-helium` (2026-12-19, Issue #230)

- Recorded separately from the 2026-12-14 live run, the 2026-12-19 `gemini-3.8-flash` live run, and offline fixture baselines (one pre-declared live run; no retries or cherry-picking).
- Commit (`origin/main` after PR #247): `1fc824c1404153e5a3cd5509ea6ca0a819133a5b`
- Model: `gemini-4-helium` (verified via `GET /v1beta/models` -> `models/gemini-4-helium`, `temperature=0.0`, OpenAI-compatible endpoint `https://generativelanguage.googleapis.com/v1beta/openai`)
- Run window: `2026-12-19 10:55:24 +08` to `2026-12-19 11:04:50 +08` (`566 s` wall-clock for 52 questions x 2 arms = 104 API calls; 0 API errors)
- Engine: `relate 1.5.0 (embedded)`
- JSON artifact: [`comparison_live_2026-12-19_gemini-4-helium.json`](comparison_live_2026-12-19_gemini-4-helium.json)

## Command

```bash
OPENAI_API_KEY="$GEMINI_API_KEY" uv run python examples/llm/eval/run_comparison.py \
  --live --record \
  --recordings-dir /workspace/ontographia-230-live-run/gemini-4-helium/recordings \
  --json-out /workspace/ontographia-230-live-run/gemini-4-helium/comparison.json \
  --model gemini-4-helium \
  --temperature 0.0 \
  --base-url https://generativelanguage.googleapis.com/v1beta/openai
```

## Summary Table (All 3 Domains, 52 Questions)

| Domain | Arm | N | Validated | Unsupported | Invented Vocab | Unbound Literals | Write Clauses | Value Repairs | Value Rejects | Exact Exec | Exact Exec (Ref: Names) | Soft Exec | Soft F1 |
|--------|-----|---:|----------:|------------:|---------------:|-----------------:|--------------:|--------------:|--------------:|-----------:|------------------------:|----------:|--------:|
| lerobot_mujoco | intent_first | 12 | 12/12 (100.0%) | 0 | 0 | 0 | 0 | 0 | 0 | 1/12 (8.3%) | 0/12 (0.0%) | 1/12 (8.3%) | 0.0833 |
| lerobot_mujoco | intent_first+value_linking | 12 | 12/12 (100.0%) | 0 | 0 | 0 | 0 | 1 | 0 | 1/12 (8.3%) | 0/12 (0.0%) | 1/12 (8.3%) | 0.0833 |
| lerobot_mujoco | direct_text2cypher | 12 | 12/12 (100.0%) | 0 | 0 | 72 | 0 | 0 | 0 | 0/12 (0.0%) | 0/12 (0.0%) | 0/12 (0.0%) | 0.0000 |
| lerobot_mujoco_large | intent_first | 32 | 32/32 (100.0%) | 0 | 0 | 0 | 0 | 0 | 0 | 1/32 (3.1%) | 1/32 (3.1%) | 2/32 (6.2%) | 0.0625 |
| lerobot_mujoco_large | intent_first+value_linking | 32 | 17/32 (53.1%) | 0 | 0 | 0 | 0 | 0 | 15 | 1/32 (3.1%) | 1/32 (3.1%) | 2/32 (6.2%) | 0.0625 |
| lerobot_mujoco_large | direct_text2cypher | 32 | 32/32 (100.0%) | 0 | 0 | 73 | 0 | 0 | 0 | 2/32 (6.2%) | 2/32 (6.2%) | 3/32 (9.4%) | 0.0938 |
| manufacturing | intent_first | 8 | 8/8 (100.0%) | 0 | 0 | 0 | 0 | 0 | 0 | 7/8 (87.5%) | 0/8 (0.0%) | 7/8 (87.5%) | 0.8750 |
| manufacturing | intent_first+value_linking | 8 | 8/8 (100.0%) | 0 | 0 | 0 | 0 | 0 | 0 | 7/8 (87.5%) | 0/8 (0.0%) | 7/8 (87.5%) | 0.8750 |
| manufacturing | direct_text2cypher | 8 | 8/8 (100.0%) | 0 | 0 | 8 | 0 | 0 | 0 | 6/8 (75.0%) | 0/8 (0.0%) | 6/8 (75.0%) | 0.7500 |
| **Overall** | **intent_first** | **52** | **52/52 (100.0%)** | **0** | **0** | **0** | **0** | **0** | **0** | **9/52 (17.3%)** | **1/52 (1.9%)** | **10/52 (19.2%)** | **0.1923** |
| **Overall** | **intent_first+value_linking** | **52** | **37/52 (71.2%)** | **0** | **0** | **0** | **0** | **1** | **15** | **9/52 (17.3%)** | **1/52 (1.9%)** | **10/52 (19.2%)** | **0.1923** |
| **Overall** | **direct_text2cypher** | **52** | **52/52 (100.0%)** | **0** | **0** | **153** | **0** | **0** | **0** | **8/52 (15.4%)** | **2/52 (3.8%)** | **9/52 (17.3%)** | **0.1731** |

## `lerobot_mujoco_large` Per-Category Breakdown

| Category | intent_first (Exact / Soft) | intent_first+value_linking (Exact / Soft / Rejects) | direct_text2cypher (Exact / Soft / Unbound) |
|----------|-----------------------------|-----------------------------------------------------|---------------------------------------------|
| single_hop (/8) | 0/8 / 0/8 | 0/8 / 0/8 (7 rejects) | 0/8 / 0/8 (23 unbound) |
| multi_hop (/8) | 0/8 / 0/8 | 0/8 / 0/8 (7 rejects) | 0/8 / 0/8 (30 unbound) |
| filter (/8) | 0/8 / 0/8 | 0/8 / 0/8 (1 reject) | 0/8 / 0/8 (20 unbound) |
| aggregation (/8) | 1/8 / 2/8 | 1/8 / 2/8 (0 rejects) | 2/8 / 3/8 (0 unbound) |

## Fairness (`schema_text_sha256` Parity)

All 3 domains passed `same_model=True`, `same_settings=True`, `same_schema_text=True`, `schema_text_matches_current=True`:
- `lerobot_mujoco`: `sha256:17e2beea73992314069c93f8e44c1bd21b024f6480528d3875ebef06c7592a18`
- `lerobot_mujoco_large`: `sha256:aec01d170c2625db36f75fcc803223cfae365ca4c9ad0032c3ae63aca2e928f5`
- `manufacturing`: `sha256:de43a992b27df0f76e7b2a6dba6a06d4716a5dae10052166627c3f375fe04647`
