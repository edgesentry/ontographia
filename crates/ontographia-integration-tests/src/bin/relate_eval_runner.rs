//! Offline Cypher evaluation runner backed by embedded Relate (dev/eval only).
//!
//! Loads either a pinned priora Parquet snapshot directory (`--priora-snapshot`)
//! or a JSON graph fixture (`--json-graph`) into an in-memory Relate database,
//! switches the connection to `AccessMode::Read`, executes one parameter-bound
//! Cypher query, and prints canonical JSON to stdout.
//!
//! External dependency attribution:
//! Relate (`relate` crate, Apache-2.0, https://github.com/relatedb/relate) is
//! external OSS by Neo4j.

use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use ontographia_integration_tests::{execute_readonly, load_json_graph, load_priora_snapshot};
use relate::Connection;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct QueryRequest {
    query: String,
    #[serde(default)]
    params: serde_json::Value,
}

#[derive(Debug, Default)]
struct RunnerArgs {
    priora_snapshot: Option<PathBuf>,
    json_graph: Option<PathBuf>,
    query: Option<String>,
    params_raw: Option<String>,
    stdin_json: bool,
    stdin_ndjson: bool,
}

fn parse_args() -> Result<RunnerArgs, String> {
    let mut out = RunnerArgs::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--priora-snapshot" => {
                let val = args
                    .next()
                    .ok_or("--priora-snapshot requires a directory path")?;
                out.priora_snapshot = Some(PathBuf::from(val));
            }
            "--json-graph" => {
                let val = args.next().ok_or("--json-graph requires a file path")?;
                out.json_graph = Some(PathBuf::from(val));
            }
            "--query" => {
                let val = args.next().ok_or("--query requires a Cypher string")?;
                out.query = Some(val);
            }
            "--params" => {
                let val = args.next().ok_or("--params requires a JSON object")?;
                out.params_raw = Some(val);
            }
            "--stdin-json" => {
                out.stdin_json = true;
            }
            "--stdin-ndjson" => {
                out.stdin_ndjson = true;
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
    }
    Ok(out)
}

fn open_graph(args: &RunnerArgs) -> Result<Connection, String> {
    match (&args.priora_snapshot, &args.json_graph) {
        (Some(dir), None) => load_priora_snapshot(dir),
        (None, Some(path)) => load_json_graph(path),
        (Some(_), Some(_)) => {
            Err("specify either --priora-snapshot or --json-graph, not both".to_owned())
        }
        (None, None) => Err("must specify --priora-snapshot or --json-graph".to_owned()),
    }
}

fn error_payload(message: impl Into<String>) -> serde_json::Value {
    serde_json::json!({
        "ok": false,
        "error_kind": "runtime_error",
        "error": message.into(),
        "neo4j_code": "Neo.ClientError.Statement.ArgumentError",
        "error_class": "InvalidRequest",
    })
}

fn single_request(args: &RunnerArgs) -> Result<serde_json::Value, String> {
    let (query_text, params_val) = if args.stdin_json {
        let mut buf = String::new();
        io::stdin()
            .read_to_string(&mut buf)
            .map_err(|err| format!("failed to read stdin: {err}"))?;
        let req: QueryRequest = serde_json::from_str(&buf)
            .map_err(|err| format!("failed to parse stdin JSON request: {err}"))?;
        (req.query, req.params)
    } else {
        let q = args
            .query
            .clone()
            .ok_or("must specify --query, --stdin-json, or --stdin-ndjson")?;
        let p = match &args.params_raw {
            Some(s) => serde_json::from_str::<serde_json::Value>(s)
                .map_err(|err| format!("invalid --params JSON: {err}"))?,
            None => serde_json::Value::Null,
        };
        (q, p)
    };

    let mut conn = open_graph(args)?;
    Ok(execute_readonly(&mut conn, &query_text, &params_val))
}

fn ndjson_requests(args: &RunnerArgs) -> Result<(), String> {
    let mut conn = open_graph(args)?;
    let stdin = io::stdin();
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    for (line_no, line_res) in stdin.lock().lines().enumerate() {
        let line = line_res.map_err(|err| format!("failed to read stdin: {err}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let payload = match serde_json::from_str::<QueryRequest>(&line) {
            Ok(req) => execute_readonly(&mut conn, &req.query, &req.params),
            Err(err) => error_payload(format!(
                "failed to parse stdin NDJSON request on line {}: {err}",
                line_no + 1
            )),
        };
        let text = serde_json::to_string(&payload)
            .map_err(|err| format!("failed to serialize JSON output: {err}"))?;
        writeln!(stdout, "{text}")
            .map_err(|err| format!("failed to write stdout: {err}"))?;
        stdout
            .flush()
            .map_err(|err| format!("failed to flush stdout: {err}"))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(args) => args,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::from(2);
        }
    };

    if args.stdin_ndjson {
        if args.stdin_json || args.query.is_some() {
            eprintln!("error: --stdin-ndjson cannot be combined with --stdin-json or --query");
            return ExitCode::from(2);
        }
        return match ndjson_requests(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(2)
            }
        };
    }
    if args.stdin_json && args.query.is_some() {
        eprintln!("error: --stdin-json cannot be combined with --query");
        return ExitCode::from(2);
    }

    match single_request(&args) {
        Ok(payload) => match serde_json::to_string(&payload) {
            Ok(text) => {
                println!("{text}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("error: failed to serialize JSON output: {err}");
                ExitCode::from(2)
            }
        },
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(2)
        }
    }
}
