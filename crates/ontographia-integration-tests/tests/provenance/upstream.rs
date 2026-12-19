use super::*;

#[test]
fn upstream_commit_of_referenced_node_is_recorded_on_embedded_relate_run() {
    let run = mjcf_run();
    assert!(
        run.answer_rows.iter().any(|row| {
            row.get("asset_id").and_then(|value| value.as_str()) == Some(ROBOTSTUDIO_ASSET_ID)
        }),
        "MJCF Intent must reference {ROBOTSTUDIO_ASSET_ID}: {:?}",
        run.answer_rows
    );
    let row = run
        .metadata_rows
        .iter()
        .find(|row| {
            row.get("asset__id").and_then(|value| value.as_str()) == Some(ROBOTSTUDIO_ASSET_ID)
        })
        .expect("metadata row for robotstudio asset");
    let upstream_commit = row
        .get("asset__upstream_commit")
        .and_then(|value| value.as_str())
        .expect("Relate metadata row upstream_commit");
    let retrieved_at = row
        .get("asset__retrieved_at")
        .and_then(|value| value.as_str())
        .expect("Relate metadata row retrieved_at");
    assert_eq!(upstream_commit, ROBOTSTUDIO_UPSTREAM_COMMIT);

    let node = run
        .referenced_nodes
        .iter()
        .find(|node| node.id == ROBOTSTUDIO_ASSET_ID)
        .expect("referenced robotstudio node");
    assert_eq!(node.upstream_commit.as_deref(), Some(upstream_commit));
    assert_eq!(node.retrieved_at.as_deref(), Some(retrieved_at));

    let node_iri = priora_node_iri(SNAPSHOT_ID, ROBOTSTUDIO_ASSET_ID);
    let graph = parse_turtle(run.provenance.turtle.as_bytes());
    assert_eq!(
        one_literal(&graph, &node_iri, &priora("upstream_commit")),
        upstream_commit
    );
    assert!(has_triple(
        &graph,
        &node_iri,
        &prov("generatedAtTime"),
        &typed_literal_object(retrieved_at, XSD_DATE_TIME)
    ));
    assert_eq!(
        one_literal(&graph, &node_iri, &otg("snapshotId")),
        SNAPSHOT_ID
    );

    let priora_graph = parse_turtle(PRIORA_TURTLE);
    assert!(
        subjects_of_type(&priora_graph, &prov("Entity")).contains(&node_iri),
        "{node_iri} must be a node entity in the committed priora export"
    );
}
