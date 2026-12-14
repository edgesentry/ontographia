use std::path::{Path, PathBuf};

use serde_yaml::Value;

const REQUIRED_PATHS: &[&str] = &[
    "crates/ontographia-ffi/**",
    "examples/plm/browser-spike/wasm/**",
    "crates/ontographia-core/**",
    "crates/ontographia-adapters/**",
    "crates/ontographia-schema/**",
    "scripts/miri.sh",
    ".github/workflows/miri.yml",
    "Cargo.toml",
    "Cargo.lock",
    "examples/manufacturing.linkml.yaml",
    "examples/plm/plm.linkml.yaml",
    "examples/plm/intents/01_affected_products.json",
    "examples/part_usage.linkml.yaml",
    "examples/part_usage_not_exists.json",
];

const FORBIDDEN_RUN_PATTERNS: &[&str] = &["|| true", "|| :", "set +e"];
const EXPECTED_MIRI_COMMAND: &str = "bash scripts/miri.sh";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn load_yaml(path: &Path) -> Value {
    let content = std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
    serde_yaml::from_str(&content)
        .unwrap_or_else(|err| panic!("failed to parse {} as YAML: {err}", path.display()))
}

fn as_mapping<'a>(val: &'a Value, ctx: &str) -> &'a serde_yaml::Mapping {
    val.as_mapping()
        .unwrap_or_else(|| panic!("{ctx}: expected YAML mapping"))
}

fn map_get<'a>(map: &'a serde_yaml::Mapping, key: &str, ctx: &str) -> &'a Value {
    map.get(Value::String(key.to_owned()))
        .unwrap_or_else(|| panic!("{ctx}: missing required key `{key}`"))
}

fn assert_paths_cover_required(trigger: &serde_yaml::Mapping, ctx: &str) {
    let paths = map_get(trigger, "paths", ctx)
        .as_sequence()
        .unwrap_or_else(|| panic!("{ctx}.paths: expected sequence"));
    let path_strs: Vec<&str> = paths.iter().filter_map(Value::as_str).collect();
    for required in REQUIRED_PATHS {
        assert!(
            path_strs.contains(required),
            "{ctx}.paths must include `{required}`, got {path_strs:?}"
        );
    }
}

fn is_dated_nightly(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("nightly-") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('-').collect();
    parts.len() == 3
        && parts[0].len() == 4
        && parts[1].len() == 2
        && parts[2].len() == 2
        && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit()))
}

fn assert_weekly_cron(cron: &str, ctx: &str) {
    let fields: Vec<&str> = cron.split_whitespace().collect();
    assert_eq!(
        fields.len(),
        5,
        "{ctx}: expected 5-field cron expression, got `{cron}`"
    );

    let [minute, hour, dom, month, dow] = [fields[0], fields[1], fields[2], fields[3], fields[4]];
    let valid_minute = !minute.is_empty()
        && minute.bytes().all(|b| b.is_ascii_digit())
        && minute.parse::<u8>().is_ok_and(|m| m <= 59);
    assert!(
        valid_minute,
        "{ctx}: minute field must be a fixed number 0-59, got `{minute}`"
    );

    let valid_hour = !hour.is_empty()
        && hour.bytes().all(|b| b.is_ascii_digit())
        && hour.parse::<u8>().is_ok_and(|h| h <= 23);
    assert!(
        valid_hour,
        "{ctx}: hour field must be a fixed number 0-23, got `{hour}`"
    );

    assert_eq!(
        dom, "*",
        "{ctx}: day-of-month field must be `*` for weekly schedule, got `{dom}`"
    );
    assert_eq!(
        month, "*",
        "{ctx}: month field must be `*` for weekly schedule, got `{month}`"
    );

    let valid_dow = dow.len() == 1 && matches!(dow.as_bytes()[0], b'0'..=b'7');
    assert!(
        valid_dow,
        "{ctx}: day-of-week field must be a single value 0-7, got `{dow}`"
    );
}

fn assert_no_continue_on_error(map: &serde_yaml::Mapping, ctx: &str) {
    if let Some(val) = map.get(Value::String("continue-on-error".to_owned())) {
        assert_ne!(
            val.as_bool(),
            Some(true),
            "{ctx}: `continue-on-error: true` is forbidden"
        );
    }
}

#[test]
fn miri_workflow_has_required_triggers_toolchain_and_fail_closed_settings() {
    let root = repo_root();
    let workflow_path = root.join(".github/workflows/miri.yml");
    let doc = load_yaml(&workflow_path);
    let top = as_mapping(&doc, "miri.yml");

    let on = as_mapping(map_get(top, "on", "miri.yml"), "miri.yml.on");

    // 1. push & pull_request with path filters
    let push = as_mapping(map_get(on, "push", "miri.yml.on"), "miri.yml.on.push");
    assert_paths_cover_required(push, "miri.yml.on.push");

    let pr = as_mapping(
        map_get(on, "pull_request", "miri.yml.on"),
        "miri.yml.on.pull_request",
    );
    assert_paths_cover_required(pr, "miri.yml.on.pull_request");

    // 2. schedule (weekly cron) & workflow_dispatch
    let schedule = map_get(on, "schedule", "miri.yml.on")
        .as_sequence()
        .expect("miri.yml.on.schedule: expected sequence");
    assert_eq!(
        schedule.len(),
        1,
        "miri.yml.on.schedule must contain exactly one weekly cron entry"
    );
    let first_sched = as_mapping(&schedule[0], "miri.yml.on.schedule[0]");
    let cron = map_get(first_sched, "cron", "miri.yml.on.schedule[0]")
        .as_str()
        .expect("cron must be a string");
    assert_weekly_cron(cron, "miri.yml.on.schedule[0].cron");
    assert!(
        on.contains_key(Value::String("workflow_dispatch".to_owned())),
        "miri.yml.on must include `workflow_dispatch`"
    );

    // 3. jobs: a single job must have timeout, pinned dated nightly with miri+rust-src,
    // no continue-on-error, and exact `bash scripts/miri.sh` without error suppression.
    let jobs = as_mapping(map_get(top, "jobs", "miri.yml"), "miri.yml.jobs");
    assert!(!jobs.is_empty(), "miri.yml.jobs must not be empty");

    let mut has_valid_miri_job = false;

    for (job_name, job_val) in jobs {
        let name = job_name.as_str().unwrap_or("<unknown>");
        let ctx = format!("miri.yml.jobs.{name}");
        let job = as_mapping(job_val, &ctx);

        assert_no_continue_on_error(job, &ctx);

        let timeout = map_get(job, "timeout-minutes", &ctx)
            .as_u64()
            .unwrap_or_else(|| panic!("{ctx}.timeout-minutes must be a positive integer"));
        assert!(timeout > 0, "{ctx}.timeout-minutes must be > 0");

        let mut job_has_dated_nightly = false;
        if let Some(env_val) = job.get(Value::String("env".to_owned())) {
            let env = as_mapping(env_val, &format!("{ctx}.env"));
            if let Some(tc) = env
                .get(Value::String("MIRI_TOOLCHAIN".to_owned()))
                .and_then(Value::as_str)
            {
                assert!(
                    is_dated_nightly(tc),
                    "{ctx}.env.MIRI_TOOLCHAIN must be a pinned dated nightly (nightly-YYYY-MM-DD), got `{tc}`"
                );
                job_has_dated_nightly = true;
            }
        }

        let mut job_installs_miri_components = false;
        let mut job_runs_miri_script = false;
        let steps = map_get(job, "steps", &ctx)
            .as_sequence()
            .unwrap_or_else(|| panic!("{ctx}.steps: expected sequence"));
        for (idx, step_val) in steps.iter().enumerate() {
            let step_ctx = format!("{ctx}.steps[{idx}]");
            let step = as_mapping(step_val, &step_ctx);
            assert_no_continue_on_error(step, &step_ctx);
            if let Some(run) = step
                .get(Value::String("run".to_owned()))
                .and_then(Value::as_str)
            {
                for forbidden in FORBIDDEN_RUN_PATTERNS {
                    assert!(
                        !run.contains(forbidden),
                        "{step_ctx}.run must not suppress errors with `{forbidden}`"
                    );
                }
                if run.contains("rustup toolchain install")
                    && run.contains("MIRI_TOOLCHAIN")
                    && run.contains("miri")
                    && run.contains("rust-src")
                {
                    job_installs_miri_components = true;
                }
                if run.trim() == EXPECTED_MIRI_COMMAND {
                    job_runs_miri_script = true;
                }
            }
        }

        if job_has_dated_nightly && job_installs_miri_components && job_runs_miri_script {
            has_valid_miri_job = true;
        }
    }

    assert!(
        has_valid_miri_job,
        "miri.yml must have a single job with pinned dated MIRI_TOOLCHAIN, miri+rust-src install, timeout-minutes, no continue-on-error, and exact `bash scripts/miri.sh` step"
    );

    // 4. Existing ci.yml must remain untouched by Miri
    let ci_content = std::fs::read_to_string(root.join(".github/workflows/ci.yml"))
        .expect("failed to read .github/workflows/ci.yml");
    assert!(
        !ci_content.contains("miri.sh"),
        "ci.yml must not run scripts/miri.sh"
    );
}
