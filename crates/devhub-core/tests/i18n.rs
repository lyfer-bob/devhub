//! The core's language switch end to end: English by default, Thai after `PATCH /settings`
//! `{"language":"th"}`, and back. Its own test binary (the language is one process-wide value,
//! so other test files never switch it).

mod common;

use common::call;
use serde_json::json;

#[tokio::test]
async fn messages_follow_the_language_setting() {
    let data = tempfile::tempdir().unwrap();
    let core = devhub_core::testing::core_with(data.path(), devhub_core::Services::default());
    let bad_run = || call(&core, "POST", "/claude/runs", Some(json!({ "projectId": "x", "prompt": "hi" })));
    let pairing = || call(&core, "POST", "/telegram/pairing", None);

    assert_eq!(bad_run().await, (400, json!({ "error": "bad_request", "message": "projectId must be a number" })));
    assert_eq!(pairing().await.1["message"], "Paste the bot token first");

    assert_eq!(call(&core, "PATCH", "/settings", Some(json!({ "language": "th" }))).await.0, 200);
    assert_eq!(bad_run().await.1["message"], "projectId ต้องเป็นตัวเลข");
    assert_eq!(pairing().await.1["message"], "วาง bot token ก่อน");
    assert!(devhub_core::telegram::text::redact_secrets("token=abcdefgh123").contains("[ซ่อน]"));

    assert_eq!(call(&core, "PATCH", "/settings", Some(json!({ "language": "en" }))).await.0, 200);
    assert_eq!(bad_run().await.1["message"], "projectId must be a number");
}
