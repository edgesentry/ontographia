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

use std::io::{self, Read};
use std::path::PathBuf;
use std::process::ExitCode;

use ontographia_integration_tests::{execute_readonly, load_json_graph, load_priora_snapshot};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct QueryRequest {
    query: String,
    #[serde(default)]
    params: serde_json::Value,
}

fn parse_args_and_run() -> Result<serde_json::Value, String> {
    let mut args = std::env::args().skip(1);
    let mut priora_snapshot: Option<PathBuf> = None;
    let mut json_graph: Option<PathBuf> = None;
    let mut query: Option<String> = None;
    let mut params_raw: Option<String> = None;
    let mut stdin_json = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--priora-snapshot" => {
                let val = args
                    .next()
                    .ok_or("--priora-snapshot requires a directory path")?;
                priora_snapshot = Some(PathBuf::from(val));
            }
            "--json-graph" => {
                let val = args.next().ok_or("--json-graph requires a file path")?;
                json_graph = Some(PathBuf::from(val));
            }
            "--query" => {
                let val = args.next().ok_or("--query requires a Cypher string")?;
                query = Some(val);
            }
            "--params" => {
                let val = args.next().ok_or("--params requires a JSON object")?;
                params_raw = Some(val);
            }
            "--stdin-json" => {
                stdin_json = true;
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
    }

    let mut conn = match (priora_snapshot, json_graph) {
        (Some(dir), None) => load_priora_snapshot(&dir)?,
        (None, Some(path)) => load_json_graph(&path)?,
        (Some(_), Some(_)) => {
            return Err("specify either --priora-snapshot or --json-graph, not both".to_owned())
        }
        (None, None) => return Err("must specify --priora-snapshot or --json-graph".to_owned()),
    };

    let (query_text, params_val) = if stdin_json {
        let mut buf = String::new();
        io::stdin()
            .read_to_string(&mut buf)
            .map_err(|err| format!("failed to read stdin: {err}"))?;
        let req: QueryRequest = serde_json::from_str(&buf)
            .map_err(|err| format!("failed to parse stdin JSON request: {err}"))?;
        (req.query, req.params)
    } else {
        let q = query.ok_or("must specify --query or --stdin-json")?;
        let p = match params_raw {
            Some(s) => serde_json::from_str::<serde_json::Value>(&s)
                .map_err(|err| format!("invalid --params JSON: {err}"))?,
            None => serde_json::Value::Null,
        };
        (q, p)
    };

    Ok(execute_readonly(&mut conn, &query_text, &params_val))
}

fn main() -> ExitCode {
    match parse_args_and_run() {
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
