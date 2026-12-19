use serde_json::{json, Value as JsonValue};

#[derive(Debug, Clone)]
pub struct QuestionSpec {
    pub id: &'static str,
    pub category: &'static str,
    pub question: &'static str,
    pub intent: JsonValue,
}

fn class(alias: &str, class_name: &str) -> JsonValue {
    json!({"alias": alias, "class": class_name})
}

fn step(relation: &str, direction: &str, to: JsonValue, from: Option<&str>) -> JsonValue {
    let mut value = json!({
        "relationship": relation,
        "direction": direction,
        "to": to,
    });
    if let Some(from_alias) = from {
        value["from"] = json!(from_alias);
    }
    value
}

fn filter(alias: &str, property: &str, op: &str, value: JsonValue) -> JsonValue {
    json!({
        "alias": alias,
        "property": property,
        "op": op,
        "value": value,
    })
}

fn ret(alias: &str, property: &str, as_name: &str) -> JsonValue {
    json!({
        "alias": alias,
        "property": property,
        "as_name": as_name,
    })
}

fn agg_ret(alias: &str, property: Option<&str>, aggregate: &str, as_name: &str) -> JsonValue {
    let mut value = json!({
        "alias": alias,
        "aggregate": aggregate,
        "as_name": as_name,
    });
    if let Some(property_name) = property {
        value["property"] = json!(property_name);
    }
    value
}

fn order(alias: &str, property: &str) -> JsonValue {
    json!({
        "alias": alias,
        "property": property,
        "descending": false,
    })
}

fn intent(
    start: JsonValue,
    traverse: Vec<JsonValue>,
    filters: Vec<JsonValue>,
    returns: Vec<JsonValue>,
    order_by: Option<JsonValue>,
    limit: Option<u64>,
) -> JsonValue {
    let mut value = json!({
        "start": start,
        "traverse": traverse,
        "filter": filters,
        "return": returns,
    });
    if let Some(order_spec) = order_by {
        value["order_by"] = order_spec;
    }
    if let Some(limit_count) = limit {
        value["limit"] = json!(limit_count);
    }
    value
}

fn datasets_using_robot_intent(robot_id: &str) -> JsonValue {
    intent(
        class("d", "Dataset"),
        vec![step("uses", "out", class("r", "Robot"), None)],
        vec![filter("r", "id", "eq", json!(robot_id))],
        vec![ret("d", "id", "dataset")],
        Some(order("d", "id")),
        None,
    )
}

fn assets_describing_robot_intent(robot_id: &str) -> JsonValue {
    intent(
        class("a", "SimulationAsset"),
        vec![step("describes", "out", class("r", "Robot"), None)],
        vec![filter("r", "id", "eq", json!(robot_id))],
        vec![ret("a", "id", "asset"), ret("a", "format", "format")],
        Some(order("a", "id")),
        None,
    )
}

fn models_for_robot_intent(robot_id: &str, limit: Option<u64>) -> JsonValue {
    intent(
        class("m", "Model"),
        vec![
            step("derived_from", "out", class("d", "Dataset"), None),
            step("uses", "out", class("r", "Robot"), None),
        ],
        vec![filter("r", "id", "eq", json!(robot_id))],
        vec![ret("m", "id", "model"), ret("d", "id", "dataset")],
        Some(order("m", "id")),
        limit,
    )
}

fn dataset_filter_intent(
    filters: Vec<JsonValue>,
    returns: Vec<JsonValue>,
) -> JsonValue {
    intent(
        class("d", "Dataset"),
        vec![],
        filters,
        returns,
        Some(order("d", "id")),
        None,
    )
}

fn grouped_robot_aggregate_intent(
    aggregate: &str,
    property: Option<&str>,
    as_name: &str,
    extra_step: Option<JsonValue>,
) -> JsonValue {
    let mut traverse = vec![step("uses", "out", class("r", "Robot"), None)];
    if let Some(branch) = extra_step {
        traverse.push(branch);
    }
    intent(
        class("d", "Dataset"),
        traverse,
        vec![],
        vec![
            ret("r", "id", "robot_id"),
            agg_ret("d", property, aggregate, as_name),
        ],
        Some(order("r", "id")),
        None,
    )
}

pub fn specs() -> Vec<QuestionSpec> {
    vec![
        QuestionSpec {
            id: "large-sh-01",
            category: "single_hop",
            question: "Which datasets use the Unitree-H1 robot?",
            intent: datasets_using_robot_intent("Unitree-H1"),
        },
        QuestionSpec {
            id: "large-sh-02",
            category: "single_hop",
            question: "Which datasets use the UFactory-xArm7 robot?",
            intent: datasets_using_robot_intent("UFactory-xArm7"),
        },
        QuestionSpec {
            id: "large-sh-03",
            category: "single_hop",
            question: "Which simulation assets describe the ALOHA robot, and what format is each asset?",
            intent: assets_describing_robot_intent("ALOHA"),
        },
        QuestionSpec {
            id: "large-sh-04",
            category: "single_hop",
            question: "Which simulation assets describe the UR5e robot, and what format is each asset?",
            intent: assets_describing_robot_intent("UR5e"),
        },
        QuestionSpec {
            id: "large-sh-05",
            category: "single_hop",
            question: "Which simulation assets describe the Unitree-G1 robot, and what format is each asset?",
            intent: assets_describing_robot_intent("Unitree-G1"),
        },
        QuestionSpec {
            id: "large-sh-06",
            category: "single_hop",
            question: "Which tasks are recorded for the dataset 0xNOY/so101_wn?",
            intent: intent(
                class("d", "Dataset"),
                vec![step("has_task", "out", class("t", "Task"), None)],
                vec![filter("d", "id", "eq", json!("0xNOY/so101_wn"))],
                vec![ret("t", "id", "task"), ret("t", "label", "task_label")],
                Some(order("t", "id")),
                None,
            ),
        },
        QuestionSpec {
            id: "large-sh-07",
            category: "single_hop",
            question: "Which models are derived from the dataset tatsuyaaaaaaa/so_arm101_grab_red_dice?",
            intent: intent(
                class("m", "Model"),
                vec![step("derived_from", "out", class("d", "Dataset"), None)],
                vec![filter("d", "id", "eq", json!("tatsuyaaaaaaa/so_arm101_grab_red_dice"))],
                vec![ret("m", "id", "model")],
                Some(order("m", "id")),
                None,
            ),
        },
        QuestionSpec {
            id: "large-sh-08",
            category: "single_hop",
            question: "Which datasets use the Unitree-Go2 robot?",
            intent: datasets_using_robot_intent("Unitree-Go2"),
        },
        QuestionSpec {
            id: "large-mh-01",
            category: "multi_hop",
            question: "Which models are derived from datasets that use the SO-101 robot, and which dataset is each model derived from?",
            intent: models_for_robot_intent("SO-101", None),
        },
        QuestionSpec {
            id: "large-mh-02",
            category: "multi_hop",
            question: "What are the first 12 models in alphabetical id order that are derived from datasets using the ALOHA robot?",
            intent: models_for_robot_intent("ALOHA", Some(12)),
        },
        QuestionSpec {
            id: "large-mh-03",
            category: "multi_hop",
            question: "Which models are derived from datasets that use the Franka-Panda robot?",
            intent: models_for_robot_intent("Franka-Panda", None),
        },
        QuestionSpec {
            id: "large-mh-04",
            category: "multi_hop",
            question: "Which models are derived from datasets that use the UFactory-xArm7 robot?",
            intent: models_for_robot_intent("UFactory-xArm7", None),
        },
        QuestionSpec {
            id: "large-mh-05",
            category: "multi_hop",
            question: "What are the first 10 models in alphabetical id order that are derived from datasets using the LeKiwi robot?",
            intent: models_for_robot_intent("LeKiwi", Some(10)),
        },
        QuestionSpec {
            id: "large-mh-06",
            category: "multi_hop",
            question: "Which task is recorded in the dataset from which the model BrunoM42/pi0_aloha_transfer_cube is derived?",
            intent: intent(
                class("m", "Model"),
                vec![
                    step("derived_from", "out", class("d", "Dataset"), None),
                    step("has_task", "out", class("t", "Task"), Some("d")),
                ],
                vec![filter("m", "id", "eq", json!("BrunoM42/pi0_aloha_transfer_cube"))],
                vec![
                    ret("d", "id", "dataset"),
                    ret("t", "id", "task"),
                    ret("t", "label", "task_label"),
                ],
                Some(order("t", "id")),
                None,
            ),
        },
        QuestionSpec {
            id: "large-mh-07",
            category: "multi_hop",
            question: "Which tasks are recorded in datasets that use the Unitree-H1 robot?",
            intent: intent(
                class("d", "Dataset"),
                vec![
                    step("uses", "out", class("r", "Robot"), None),
                    step("has_task", "out", class("t", "Task"), Some("d")),
                ],
                vec![filter("r", "id", "eq", json!("Unitree-H1"))],
                vec![
                    ret("d", "id", "dataset"),
                    ret("t", "id", "task"),
                    ret("t", "label", "task_label"),
                ],
                Some(order("t", "id")),
                None,
            ),
        },
        QuestionSpec {
            id: "large-mh-08",
            category: "multi_hop",
            question: "Which simulation assets describe a robot used by the dataset THULab/h1_humanoid_everyday?",
            intent: intent(
                class("a", "SimulationAsset"),
                vec![
                    step("describes", "out", class("r", "Robot"), None),
                    step("uses", "in", class("d", "Dataset"), Some("r")),
                ],
                vec![filter("d", "id", "eq", json!("THULab/h1_humanoid_everyday"))],
                vec![
                    ret("a", "id", "asset"),
                    ret("a", "format", "format"),
                    ret("r", "id", "robot"),
                ],
                Some(order("a", "id")),
                None,
            ),
        },
        QuestionSpec {
            id: "large-f-01",
            category: "filter",
            question: "Which datasets have more than 100000 total episodes?",
            intent: dataset_filter_intent(
                vec![filter("d", "total_episodes", "gt", json!(100000))],
                vec![ret("d", "id", "dataset"), ret("d", "total_episodes", "episodes")],
            ),
        },
        QuestionSpec {
            id: "large-f-02",
            category: "filter",
            question: "Which datasets were recorded at 80 frames per second?",
            intent: dataset_filter_intent(
                vec![filter("d", "fps_typed", "eq", json!(80.0))],
                vec![
                    ret("d", "id", "dataset"),
                    ret("d", "fps", "fps"),
                    ret("d", "total_episodes", "episodes"),
                ],
            ),
        },
        QuestionSpec {
            id: "large-f-03",
            category: "filter",
            question: "Which datasets use either the BSD-3-Clause or Unlicense license?",
            intent: dataset_filter_intent(
                vec![filter(
                    "d",
                    "license",
                    "in",
                    json!(["BSD-3-Clause", "Unlicense"]),
                )],
                vec![ret("d", "id", "dataset"), ret("d", "license", "license")],
            ),
        },
        QuestionSpec {
            id: "large-f-04",
            category: "filter",
            question: "Which v3.0 datasets use the SO-101 robot and include depth in their camera keys?",
            intent: intent(
                class("d", "Dataset"),
                vec![step("uses", "out", class("r", "Robot"), None)],
                vec![
                    filter("r", "id", "eq", json!("SO-101")),
                    filter("d", "camera_keys", "contains", json!("depth")),
                    filter("d", "codebase_version", "eq", json!("v3.0")),
                ],
                vec![ret("d", "id", "dataset"), ret("d", "camera_keys", "cameras")],
                Some(order("d", "id")),
                None,
            ),
        },
        QuestionSpec {
            id: "large-f-05",
            category: "filter",
            question: "Which datasets have codebase_version exactly equal to 2.1?",
            intent: dataset_filter_intent(
                vec![filter("d", "codebase_version", "eq", json!("2.1"))],
                vec![ret("d", "id", "dataset"), ret("d", "codebase_version", "version")],
            ),
        },
        QuestionSpec {
            id: "large-f-06",
            category: "filter",
            question: "Which datasets include depth cameras, run at 30 frames per second, and have more than 1000 episodes?",
            intent: dataset_filter_intent(
                vec![
                    filter("d", "camera_keys", "contains", json!("depth")),
                    filter("d", "fps_typed", "eq", json!(30.0)),
                    filter("d", "total_episodes", "gt", json!(1000)),
                ],
                vec![ret("d", "id", "dataset"), ret("d", "total_episodes", "episodes")],
            ),
        },
        QuestionSpec {
            id: "large-f-07",
            category: "filter",
            question: "Which so101_follower datasets have at least 10000 episodes?",
            intent: dataset_filter_intent(
                vec![
                    filter("d", "robot_type", "eq", json!("so101_follower")),
                    filter("d", "total_episodes", "gte", json!(10000)),
                ],
                vec![ret("d", "id", "dataset"), ret("d", "total_episodes", "episodes")],
            ),
        },
        QuestionSpec {
            id: "large-f-08",
            category: "filter",
            question: "Which datasets have gripper.pos in state_names and run at 50 frames per second?",
            intent: dataset_filter_intent(
                vec![
                    filter("d", "state_names", "contains", json!("gripper.pos")),
                    filter("d", "fps_typed", "eq", json!(50.0)),
                ],
                vec![ret("d", "id", "dataset"), ret("d", "fps", "fps")],
            ),
        },
        QuestionSpec {
            id: "large-ag-01",
            category: "aggregation",
            question: "How many datasets use each robot?",
            intent: grouped_robot_aggregate_intent("count", None, "dataset_count", None),
        },
        QuestionSpec {
            id: "large-ag-02",
            category: "aggregation",
            question: "What is the sum of dataset episodes for each robot?",
            intent: grouped_robot_aggregate_intent("sum", Some("total_episodes"), "total_episodes", None),
        },
        QuestionSpec {
            id: "large-ag-03",
            category: "aggregation",
            question: "What is the average frames-per-second value for each codebase version?",
            intent: intent(
                class("d", "Dataset"),
                vec![],
                vec![],
                vec![
                    ret("d", "codebase_version", "codebase_version"),
                    agg_ret("d", Some("fps_typed"), "avg", "average_fps"),
                ],
                Some(order("d", "codebase_version")),
                None,
            ),
        },
        QuestionSpec {
            id: "large-ag-04",
            category: "aggregation",
            question: "What is the maximum episode count for each codebase version?",
            intent: intent(
                class("d", "Dataset"),
                vec![],
                vec![],
                vec![
                    ret("d", "codebase_version", "codebase_version"),
                    agg_ret("d", Some("total_episodes"), "max", "max_episodes"),
                ],
                Some(order("d", "codebase_version")),
                None,
            ),
        },
        QuestionSpec {
            id: "large-ag-05",
            category: "aggregation",
            question: "What is the minimum dataset episode count for each robot?",
            intent: grouped_robot_aggregate_intent("min", Some("total_episodes"), "min_episodes", None),
        },
        QuestionSpec {
            id: "large-ag-06",
            category: "aggregation",
            question: "How many task links do datasets using each robot have?",
            intent: intent(
                class("d", "Dataset"),
                vec![
                    step("uses", "out", class("r", "Robot"), None),
                    step("has_task", "out", class("t", "Task"), Some("d")),
                ],
                vec![],
                vec![
                    ret("r", "id", "robot_id"),
                    agg_ret("t", None, "count", "task_link_count"),
                ],
                Some(order("r", "id")),
                None,
            ),
        },
        QuestionSpec {
            id: "large-ag-07",
            category: "aggregation",
            question: "How many models are derived from datasets using each robot?",
            intent: intent(
                class("m", "Model"),
                vec![
                    step("derived_from", "out", class("d", "Dataset"), None),
                    step("uses", "out", class("r", "Robot"), None),
                ],
                vec![],
                vec![
                    ret("r", "id", "robot_id"),
                    agg_ret("m", None, "count", "model_count"),
                ],
                Some(order("r", "id")),
                None,
            ),
        },
        QuestionSpec {
            id: "large-ag-08",
            category: "aggregation",
            question: "How many simulation assets exist for each format, and what is the alphabetically first asset id in each format?",
            intent: intent(
                class("a", "SimulationAsset"),
                vec![],
                vec![],
                vec![
                    ret("a", "format", "format"),
                    agg_ret("a", None, "count", "asset_count"),
                    agg_ret("a", Some("id"), "min", "first_asset_id"),
                ],
                Some(order("a", "format")),
                None,
            ),
        },
    ]
}
