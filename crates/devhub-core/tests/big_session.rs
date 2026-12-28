//! A session file with hundreds of MB of pictures: opened in full, without the sidecar keeping
//! the memory. In a file of its own because it sets an environment variable.
mod common;
use common::*;
use serde_json::json;
use std::time::Duration;

#[test]
fn a_big_session_is_read_in_a_process_that_ends() {
    let config = tempfile::tempdir().unwrap();
    // Before any other thread runs.
    std::env::set_var("CLAUDE_CONFIG_DIR", config.path());
    tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap().block_on(async {
        let data = tempfile::tempdir().unwrap();
        let services = devhub_core::Services { claude: claude_fake(), ..Default::default() };
        let core = devhub_core::testing::core_with(data.path(), services);
        let dir = tempfile::tempdir().unwrap();
        let path = dunce::canonicalize(dir.path()).unwrap().to_string_lossy().into_owned();
        let (st, p) = call(&core, "POST", "/claude/projects", Some(json!({ "path": path }))).await;
        assert_eq!(st, 201, "{p}");

        let sid = "aaaaaaaa-1111-4222-8333-444444444444";
        let folder = config.path().join("projects").join(devhub_core::claude::files::project_folder(&path));
        std::fs::create_dir_all(&folder).unwrap();
        let picture = json!({ "type": "image", "source": { "type": "base64", "data": "A".repeat(3_000_000) } });
        let rows: Vec<String> = (0..4)
            .map(|n| json!({ "type": "user", "uuid": format!("u{n}"), "message": { "content": [picture, { "type": "text", "text": format!("look {n}") }] } }).to_string())
            .collect();
        std::fs::write(folder.join(format!("{sid}.jsonl")), rows.join("\n")).unwrap();

        let (st, h) = call(&core, "GET", &format!("/claude/projects/{}/sessions/{sid}", p["id"]), None).await;
        assert_eq!(st, 200, "{h}");
        let texts: Vec<&str> = h["items"].as_array().unwrap().iter().map(|i| i["text"].as_str().unwrap()).collect();
        assert_eq!(texts, ["look 0", "look 1", "look 2", "look 3"]);
        assert!(!core.claude.rest(Duration::ZERO).await, "the sidecar that stays was not needed");
    });
}
