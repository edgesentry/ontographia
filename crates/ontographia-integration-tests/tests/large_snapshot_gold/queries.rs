use super::tables::{
    dataset_robot_ids, datasets_using_robot, dedup_rows, f64_prop, i64_prop, object,
    sort_rows_by_string, str_prop, JsonRow, PrioraTables,
};
use serde_json::json;
use std::collections::BTreeMap;

pub fn independent_rows(tables: &PrioraTables, question_id: &str) -> Vec<JsonRow> {
    match question_id {
        "large-sh-01" => datasets_using_robot_rows(tables, "Unitree-H1"),
        "large-sh-02" => datasets_using_robot_rows(tables, "UFactory-xArm7"),
        "large-sh-03" => assets_describing_robot_rows(tables, "ALOHA"),
        "large-sh-04" => assets_describing_robot_rows(tables, "UR5e"),
        "large-sh-05" => assets_describing_robot_rows(tables, "Unitree-G1"),
        "large-sh-06" => dataset_task_rows(tables, "0xNOY/so101_wn"),
        "large-sh-07" => models_from_dataset_rows(tables, "tatsuyaaaaaaa/so_arm101_grab_red_dice"),
        "large-sh-08" => datasets_using_robot_rows(tables, "Unitree-Go2"),
        "large-mh-01" => models_for_robot_rows(tables, "SO-101", None),
        "large-mh-02" => models_for_robot_rows(tables, "ALOHA", Some(12)),
        "large-mh-03" => models_for_robot_rows(tables, "Franka-Panda", None),
        "large-mh-04" => models_for_robot_rows(tables, "UFactory-xArm7", None),
        "large-mh-05" => models_for_robot_rows(tables, "LeKiwi", Some(10)),
        "large-mh-06" => tasks_for_model_rows(tables, "BrunoM42/pi0_aloha_transfer_cube"),
        "large-mh-07" => tasks_for_robot_rows(tables, "Unitree-H1"),
        "large-mh-08" => assets_for_dataset_robot_rows(tables, "THULab/h1_humanoid_everyday"),
        "large-f-01" => high_episode_rows(tables),
        "large-f-02" => fps80_rows(tables),
        "large-f-03" => license_in_rows(tables),
        "large-f-04" => so101_depth_v3_rows(tables),
        "large-f-05" => codebase_21_rows(tables),
        "large-f-06" => depth_fps30_episodes_rows(tables),
        "large-f-07" => so101_follower_large_rows(tables),
        "large-f-08" => gripper_50fps_rows(tables),
        "large-ag-01" => robot_dataset_count_rows(tables),
        "large-ag-02" => robot_episode_sum_rows(tables),
        "large-ag-03" => version_average_fps_rows(tables),
        "large-ag-04" => version_max_episode_rows(tables),
        "large-ag-05" => robot_min_episode_rows(tables),
        "large-ag-06" => robot_task_link_count_rows(tables),
        "large-ag-07" => robot_model_count_rows(tables),
        "large-ag-08" => asset_format_rows(tables),
        other => panic!("unknown large snapshot question id: {other}"),
    }
}

fn node_id(row: &JsonRow) -> &str {
    str_prop(row, "id").expect("node id")
}

fn datasets_using_robot_rows(tables: &PrioraTables, robot_id: &str) -> Vec<JsonRow> {
    let mut rows: Vec<JsonRow> = datasets_using_robot(tables, robot_id)
        .into_iter()
        .map(|dataset_id| object(vec![("dataset", json!(dataset_id))]))
        .collect();
    rows.sort_by(|left, right| {
        str_prop(left, "dataset")
            .unwrap_or("")
            .cmp(str_prop(right, "dataset").unwrap_or(""))
    });
    rows
}

fn assets_describing_robot_rows(tables: &PrioraTables, robot_id: &str) -> Vec<JsonRow> {
    let mut rows = Vec::new();
    for edge in tables.in_edges(robot_id, "describes") {
        let asset_id = str_prop(edge, "from").expect("asset edge source");
        let asset = tables.node(asset_id).expect("asset node");
        rows.push(object(vec![
            ("asset", json!(asset_id)),
            ("format", json!(str_prop(asset, "format").expect("asset format"))),
        ]));
    }
    sort_rows_by_string(&mut rows, "asset");
    rows
}

fn dataset_task_rows(tables: &PrioraTables, dataset_id: &str) -> Vec<JsonRow> {
    let mut rows = Vec::new();
    for edge in tables.out_edges(dataset_id, "has_task") {
        let task_id = str_prop(edge, "to").expect("task edge target");
        let task = tables.node(task_id).expect("task node");
        rows.push(object(vec![
            ("task", json!(task_id)),
            ("task_label", json!(str_prop(task, "label").expect("task label"))),
        ]));
    }
    sort_rows_by_string(&mut rows, "task");
    rows
}

fn models_from_dataset_rows(tables: &PrioraTables, dataset_id: &str) -> Vec<JsonRow> {
    let mut rows: Vec<JsonRow> = tables
        .in_edges(dataset_id, "derived_from")
        .filter_map(|edge| str_prop(edge, "from"))
        .map(|model_id| object(vec![("model", json!(model_id))]))
        .collect();
    sort_rows_by_string(&mut rows, "model");
    rows
}

fn models_for_robot_rows(
    tables: &PrioraTables,
    robot_id: &str,
    limit: Option<usize>,
) -> Vec<JsonRow> {
    let mut rows = Vec::new();
    for model in tables.nodes_of_kind("Model") {
        let model_id = node_id(model);
        for derived in tables.out_edges(model_id, "derived_from") {
            let dataset_id = str_prop(derived, "to").expect("derived dataset");
            if dataset_robot_ids(tables, dataset_id)
                .iter()
                .any(|id| id == robot_id)
            {
                rows.push(object(vec![
                    ("model", json!(model_id)),
                    ("dataset", json!(dataset_id)),
                ]));
            }
        }
    }
    sort_rows_by_string(&mut rows, "model");
    let rows = dedup_rows(rows);
    match limit {
        Some(limit_count) => rows.into_iter().take(limit_count).collect(),
        None => rows,
    }
}

fn tasks_for_model_rows(tables: &PrioraTables, model_id: &str) -> Vec<JsonRow> {
    let mut rows = Vec::new();
    for derived in tables.out_edges(model_id, "derived_from") {
        let dataset_id = str_prop(derived, "to").expect("derived dataset");
        for task_edge in tables.out_edges(dataset_id, "has_task") {
            let task_id = str_prop(task_edge, "to").expect("task target");
            let task = tables.node(task_id).expect("task node");
            rows.push(object(vec![
                ("dataset", json!(dataset_id)),
                ("task", json!(task_id)),
                ("task_label", json!(str_prop(task, "label").expect("task label"))),
            ]));
        }
    }
    sort_rows_by_string(&mut rows, "task");
    rows
}

fn tasks_for_robot_rows(tables: &PrioraTables, robot_id: &str) -> Vec<JsonRow> {
    let mut rows = Vec::new();
    for dataset_id in datasets_using_robot(tables, robot_id) {
        for task_edge in tables.out_edges(&dataset_id, "has_task") {
            let task_id = str_prop(task_edge, "to").expect("task target");
            let task = tables.node(task_id).expect("task node");
            rows.push(object(vec![
                ("dataset", json!(dataset_id.clone())),
                ("task", json!(task_id)),
                ("task_label", json!(str_prop(task, "label").expect("task label"))),
            ]));
        }
    }
    sort_rows_by_string(&mut rows, "task");
    rows
}

fn assets_for_dataset_robot_rows(tables: &PrioraTables, dataset_id: &str) -> Vec<JsonRow> {
    let mut rows = Vec::new();
    for robot_id in dataset_robot_ids(tables, dataset_id) {
        for edge in tables.in_edges(&robot_id, "describes") {
            let asset_id = str_prop(edge, "from").expect("asset source");
            let asset = tables.node(asset_id).expect("asset node");
            rows.push(object(vec![
                ("asset", json!(asset_id)),
                ("format", json!(str_prop(asset, "format").expect("asset format"))),
                ("robot", json!(robot_id.clone())),
            ]));
        }
    }
    sort_rows_by_string(&mut rows, "asset");
    rows
}

fn sorted_dataset_rows(tables: &PrioraTables, mut rows: Vec<JsonRow>) -> Vec<JsonRow> {
    let _ = tables;
    sort_rows_by_string(&mut rows, "dataset");
    rows
}

fn high_episode_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let rows = tables
        .nodes_of_kind("Dataset")
        .filter(|row| i64_prop(row, "total_episodes").is_some_and(|value| value > 100000))
        .map(|row| {
            object(vec![
                ("dataset", json!(node_id(row))),
                ("episodes", json!(i64_prop(row, "total_episodes").unwrap())),
            ])
        })
        .collect();
    sorted_dataset_rows(tables, rows)
}

fn fps80_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let rows = tables
        .nodes_of_kind("Dataset")
        .filter(|row| f64_prop(row, "fps_typed") == Some(80.0))
        .map(|row| {
            object(vec![
                ("dataset", json!(node_id(row))),
                ("fps", json!(str_prop(row, "fps").expect("fps"))),
                ("episodes", json!(i64_prop(row, "total_episodes").unwrap())),
            ])
        })
        .collect();
    sorted_dataset_rows(tables, rows)
}

fn license_in_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let rows = tables
        .nodes_of_kind("Dataset")
        .filter(|row| matches!(str_prop(row, "license"), Some("BSD-3-Clause" | "Unlicense")))
        .map(|row| {
            object(vec![
                ("dataset", json!(node_id(row))),
                ("license", json!(str_prop(row, "license").unwrap())),
            ])
        })
        .collect();
    sorted_dataset_rows(tables, rows)
}

fn so101_depth_v3_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let rows = tables
        .nodes_of_kind("Dataset")
        .filter(|row| {
            dataset_robot_ids(tables, node_id(row)).iter().any(|id| id == "SO-101")
                && str_prop(row, "camera_keys").is_some_and(|value| value.contains("depth"))
                && str_prop(row, "codebase_version") == Some("v3.0")
        })
        .map(|row| {
            object(vec![
                ("dataset", json!(node_id(row))),
                ("cameras", json!(str_prop(row, "camera_keys").unwrap())),
            ])
        })
        .collect();
    sorted_dataset_rows(tables, rows)
}

fn codebase_21_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let rows = tables
        .nodes_of_kind("Dataset")
        .filter(|row| str_prop(row, "codebase_version") == Some("2.1"))
        .map(|row| {
            object(vec![
                ("dataset", json!(node_id(row))),
                ("version", json!("2.1")),
            ])
        })
        .collect();
    sorted_dataset_rows(tables, rows)
}

fn depth_fps30_episodes_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let rows = tables
        .nodes_of_kind("Dataset")
        .filter(|row| {
            str_prop(row, "camera_keys").is_some_and(|value| value.contains("depth"))
                && f64_prop(row, "fps_typed") == Some(30.0)
                && i64_prop(row, "total_episodes").is_some_and(|value| value > 1000)
        })
        .map(|row| {
            object(vec![
                ("dataset", json!(node_id(row))),
                ("episodes", json!(i64_prop(row, "total_episodes").unwrap())),
            ])
        })
        .collect();
    sorted_dataset_rows(tables, rows)
}

fn so101_follower_large_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let rows = tables
        .nodes_of_kind("Dataset")
        .filter(|row| {
            str_prop(row, "robot_type") == Some("so101_follower")
                && i64_prop(row, "total_episodes").is_some_and(|value| value >= 10000)
        })
        .map(|row| {
            object(vec![
                ("dataset", json!(node_id(row))),
                ("episodes", json!(i64_prop(row, "total_episodes").unwrap())),
            ])
        })
        .collect();
    sorted_dataset_rows(tables, rows)
}

fn gripper_50fps_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let rows = tables
        .nodes_of_kind("Dataset")
        .filter(|row| {
            str_prop(row, "state_names").is_some_and(|value| value.contains("gripper.pos"))
                && f64_prop(row, "fps_typed") == Some(50.0)
        })
        .map(|row| {
            object(vec![
                ("dataset", json!(node_id(row))),
                ("fps", json!(str_prop(row, "fps").unwrap())),
            ])
        })
        .collect();
    sorted_dataset_rows(tables, rows)
}

fn robot_episode_pairs(tables: &PrioraTables) -> Vec<(String, i64)> {
    let mut pairs = Vec::new();
    for edge in tables.edges.iter().filter(|row| str_prop(row, "relation") == Some("uses")) {
        let dataset_id = str_prop(edge, "from").expect("dataset source");
        let robot_id = str_prop(edge, "to").expect("robot target");
        let dataset = tables.node(dataset_id).expect("dataset node");
        if let Some(episodes) = i64_prop(dataset, "total_episodes") {
            pairs.push((robot_id.to_owned(), episodes));
        }
    }
    pairs
}

fn robot_dataset_count_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for edge in tables.edges.iter().filter(|row| str_prop(row, "relation") == Some("uses")) {
        let robot_id = str_prop(edge, "to").expect("robot target").to_owned();
        *counts.entry(robot_id).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|(robot_id, count)| object(vec![("robot_id", json!(robot_id)), ("dataset_count", json!(count))]))
        .collect()
}

fn robot_episode_sum_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let mut sums: BTreeMap<String, i64> = BTreeMap::new();
    for (robot_id, episodes) in robot_episode_pairs(tables) {
        *sums.entry(robot_id).or_insert(0) += episodes;
    }
    sums.into_iter()
        .map(|(robot_id, total)| object(vec![("robot_id", json!(robot_id)), ("total_episodes", json!(total))]))
        .collect()
}

fn robot_min_episode_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let mut minimums: BTreeMap<String, i64> = BTreeMap::new();
    for edge in tables.edges.iter().filter(|row| str_prop(row, "relation") == Some("uses")) {
        let dataset_id = str_prop(edge, "from").expect("dataset source");
        let robot_id = str_prop(edge, "to").expect("robot target").to_owned();
        let dataset = tables.node(dataset_id).expect("dataset node");
        if let Some(episodes) = i64_prop(dataset, "total_episodes") {
            minimums
                .entry(robot_id)
                .and_modify(|current| *current = (*current).min(episodes))
                .or_insert(episodes);
        }
    }
    minimums
        .into_iter()
        .map(|(robot_id, minimum)| object(vec![("robot_id", json!(robot_id)), ("min_episodes", json!(minimum))]))
        .collect()
}

fn version_groups(tables: &PrioraTables) -> BTreeMap<String, Vec<JsonRow>> {
    let mut groups: BTreeMap<String, Vec<JsonRow>> = BTreeMap::new();
    for dataset in tables.nodes_of_kind("Dataset") {
        if let Some(version) = str_prop(dataset, "codebase_version") {
            groups.entry(version.to_owned()).or_default().push(dataset.clone());
        }
    }
    groups
}

fn version_average_fps_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    version_groups(tables)
        .into_iter()
        .map(|(version, rows)| {
            let mut total = 0.0_f64;
            let mut count = 0_u64;
            for row in &rows {
                if let Some(fps) = f64_prop(row, "fps_typed") {
                    total += fps;
                    count += 1;
                }
            }
            object(vec![
                ("codebase_version", json!(version)),
                ("average_fps", json!(total / count as f64)),
            ])
        })
        .collect()
}

fn version_max_episode_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    version_groups(tables)
        .into_iter()
        .map(|(version, rows)| {
            let maximum = rows
                .iter()
                .filter_map(|row| i64_prop(row, "total_episodes"))
                .max()
                .expect("maximum episodes");
            object(vec![
                ("codebase_version", json!(version)),
                ("max_episodes", json!(maximum)),
            ])
        })
        .collect()
}

fn robot_task_link_count_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for edge in tables.edges.iter().filter(|row| str_prop(row, "relation") == Some("uses")) {
        let dataset_id = str_prop(edge, "from").expect("dataset source");
        let robot_id = str_prop(edge, "to").expect("robot target").to_owned();
        let task_count = tables.out_edges(dataset_id, "has_task").count() as i64;
        *counts.entry(robot_id).or_insert(0) += task_count;
    }
    counts
        .into_iter()
        .map(|(robot_id, count)| object(vec![("robot_id", json!(robot_id)), ("task_link_count", json!(count))]))
        .collect()
}

fn robot_model_count_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for model in tables.nodes_of_kind("Model") {
        for derived in tables.out_edges(node_id(model), "derived_from") {
            let dataset_id = str_prop(derived, "to").expect("dataset target");
            for robot_id in dataset_robot_ids(tables, dataset_id) {
                *counts.entry(robot_id).or_insert(0) += 1;
            }
        }
    }
    counts
        .into_iter()
        .map(|(robot_id, count)| object(vec![("robot_id", json!(robot_id)), ("model_count", json!(count))]))
        .collect()
}

fn asset_format_rows(tables: &PrioraTables) -> Vec<JsonRow> {
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    let mut first_ids: BTreeMap<String, String> = BTreeMap::new();
    for asset in tables.nodes_of_kind("SimulationAsset") {
        let format = str_prop(asset, "format").expect("asset format").to_owned();
        let asset_id = node_id(asset).to_owned();
        *counts.entry(format.clone()).or_insert(0) += 1;
        first_ids
            .entry(format)
            .and_modify(|current| {
                if asset_id < *current {
                    *current = asset_id.clone();
                }
            })
            .or_insert(asset_id);
    }
    counts
        .into_iter()
        .map(|(format, count)| {
            object(vec![
                ("format", json!(format.clone())),
                ("asset_count", json!(count)),
                ("first_asset_id", json!(first_ids[&format])),
            ])
        })
        .collect()
}
