//! The benefit tasks of an ONVO account, as the benefits page of ONVO's app lists them. Reading only:
//! nothing is accepted, claimed or drawn, whatever the switches of a NIO account say.

use crate::welfare::{
    build_welfare_snapshot_from_responses, parse_welfare_task, post_welfare_fetch_log,
    request_welfare, response_items, write_welfare_snapshot_of, WelfareJob, WelfareResponses,
    WelfareSnapshot,
};
use nio_auth::Brand;
use nio_fetch::Transport;
use serde_json::json;

/// The kind of task ONVO's benefits page asks for.
const QUERY: &str = "business_type=105&hash_type=sha256";

pub(crate) async fn check<T: Transport>(
    transport: &T,
    job: &WelfareJob,
) -> Result<WelfareSnapshot, String> {
    let read = async |list: &str| {
        let path = format!("/n/a/csd-task/v2/{list}/page?{QUERY}");
        request_welfare(transport, job, &path, "GET", None, None, true).await
    };
    let in_progress = read("in_progress").await?;
    let finished = read("finished").await;
    let error = finished.as_ref().err();
    let error = error.map(|err| format!("已结束的任务：{err}"));
    let responses = WelfareResponses {
        in_progress: Some(in_progress),
        completed: finished.ok(),
        ..Default::default()
    };
    let over = response_items(responses.completed.as_ref()).iter();
    let snapshot = WelfareSnapshot {
        finished: over.filter_map(|v| parse_welfare_task(Some(v))).collect(),
        // They are opened in ONVO's app; the tasks they come from are listed anyway.
        boxes: Vec::new(),
        error,
        ..build_welfare_snapshot_from_responses(&responses, job.now)
    };
    write_welfare_snapshot_of(&job.account_dir, Brand::Onvo, &snapshot)?;

    let result = match snapshot.error {
        None => "success",
        Some(_) => "error",
    };
    let (tasks, claimable) = (snapshot.tasks.len(), snapshot.claimable.len());
    post_welfare_fetch_log(
        &job.data_dir,
        result,
        &format!("乐道福利 · 进行中任务 {tasks} · 可领取 {claimable}"),
        Some(&json!({"kind": "welfare", "result": result, "reason": snapshot.error})),
    );
    Ok(snapshot)
}
