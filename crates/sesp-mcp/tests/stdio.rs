//! Runs the real helper as an AI app does, with a stand-in for SESPstudio.
use serde_json::{Value, json};
use sesp_ipc::{OpenPlugin, PluginList, Reply, Server};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

struct Helper {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl Helper {
    fn start(local_app_data: Option<&Path>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sespstudio-mcp"));
        command.env_remove("LOCALAPPDATA").env_remove("USERPROFILE");
        if let Some(base) = local_app_data {
            command.env("LOCALAPPDATA", base);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            input: child.stdin.take(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            next: 0,
        }
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.input.as_mut().unwrap(), "{message}").unwrap();
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        // Everything on standard output has to be a message.
        let answer: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(answer["id"], id, "{answer}");
        answer["result"].clone()
    }

    /// As apps do that know MCP up to 2025-11-25.
    fn initialize(&mut self) -> Value {
        let result = self.ask(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }),
        );
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        result
    }

    fn list(&mut self) -> Value {
        self.ask(
            "tools/call",
            json!({"name": "list_open_plugins", "arguments": {}}),
        )
    }

    fn finish(mut self) {
        drop(self.input.take());
        assert!(self.child.wait().unwrap().success());
    }
}

fn open_plugins() -> PluginList {
    PluginList {
        plugins: vec![OpenPlugin {
            name: "[BAKU] 의상.esp".into(),
            selected: true,
            masters: vec!["Skyrim.esm".into()],
            is_new: false,
            unsaved_changes: 3,
        }],
        shown: Some("[BAKU] 의상.esp".into()),
        shown_record: None,
        not_loaded: 4,
    }
}

#[test]
fn lists_the_open_plugins_once_access_is_allowed() {
    let base = tempfile::tempdir().unwrap();
    let mut helper = Helper::start(Some(base.path()));
    let info = helper.initialize();
    assert_eq!(info["protocolVersion"], "2025-11-25");
    assert_eq!(info["serverInfo"]["name"], "sespstudio");
    let tools = helper.ask("tools/list", json!({}));
    let tools = tools["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|tool| tool["name"].as_str()).collect();
    for name in [
        "list_open_plugins",
        "plugin_contents",
        "search_records",
        "read_record",
        "find_references",
        "suggest_changes",
        "suggest_copy",
        "list_suggestions",
    ] {
        assert!(names.contains(&Some(name)), "{names:?}");
    }
    assert_eq!(tools.len(), 8);
    for tool in tools {
        let reads = !tool["name"].as_str().unwrap().starts_with("suggest");
        assert_eq!(tool["annotations"]["readOnlyHint"], reads, "{tool}");
    }

    // Without the app the answer says what to do, and the helper keeps running.
    let off = helper.list();
    assert_eq!(off["isError"], true);
    let text = off["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("is not running"), "{text}");
    let app = sesp_ipc::announce(base.path()).unwrap();
    let off = helper.list()["content"][0]["text"].to_string();
    assert!(off.contains("AI access is off"), "{off}");
    let server = Server::start(base.path(), |_| Reply::Plugins(open_plugins())).unwrap();
    let on = helper.list();
    assert_eq!(on["isError"], false);
    let found = &on["structuredContent"];
    assert_eq!(found["plugins"][0]["name"], "[BAKU] 의상.esp");
    assert_eq!(found["plugins"][0]["unsaved_changes"], 3);
    assert_eq!(found["not_loaded"], 4);
    drop(server);
    assert_eq!(helper.list()["isError"], true);
    // Left behind by a connection that nobody answers any more.
    let nobody = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = nobody.local_addr().unwrap().port();
    drop(nobody);
    let file = base.path().join("SESPstudio").join("ai-access.json");
    let key = "0".repeat(64);
    let left = json!({"version": 1, "port": port, "key": key}).to_string();
    std::fs::write(file, left).unwrap();
    let lost = helper.list()["content"][0]["text"].to_string();
    assert!(
        lost.contains("off and on again") && !lost.contains(&key),
        "{lost}"
    );
    drop(app);
    let _refusing = Server::start(base.path(), |_| Reply::Error("not now".into())).unwrap();
    assert_eq!(helper.list()["content"][0]["text"], "not now");
    helper.finish();
}

#[test]
fn answers_apps_that_use_the_newer_protocol() {
    let base = tempfile::tempdir().unwrap();
    let _server = Server::start(base.path(), |_| Reply::Plugins(open_plugins())).unwrap();
    let mut helper = Helper::start(Some(base.path()));
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
        "io.modelcontextprotocol/clientCapabilities": {}
    });
    let info = helper.ask("server/discover", json!({"_meta": meta}));
    let versions = info["supportedVersions"].as_array().unwrap();
    assert!(versions.contains(&json!("2026-07-28")), "{info}");
    let listed = helper.ask(
        "tools/call",
        json!({"name": "list_open_plugins", "arguments": {}, "_meta": meta}),
    );
    assert_eq!(listed["structuredContent"]["shown"], "[BAKU] 의상.esp");
    helper.finish();
}

#[test]
fn says_when_the_user_folder_is_unknown_or_damaged() {
    let mut helper = Helper::start(None);
    helper.initialize();
    let text = helper.list()["content"][0]["text"].to_string();
    assert!(text.contains("LOCALAPPDATA"), "{text}");
    helper.finish();
    let base = tempfile::tempdir().unwrap();
    std::fs::create_dir(base.path().join("SESPstudio")).unwrap();
    let file = base.path().join("SESPstudio").join("ai-access.json");
    std::fs::write(file, "{}").unwrap();
    let mut helper = Helper::start(Some(base.path()));
    helper.initialize();
    let text = helper.list()["content"][0]["text"].to_string();
    assert!(text.contains("did not answer"), "{text}");
    helper.finish();
}

#[test]
fn passes_questions_on_with_their_defaults() {
    let base = tempfile::tempdir().unwrap();
    let _server = Server::start(base.path(), |request| {
        Reply::Data(json!({ "asked": format!("{request:?}") }))
    })
    .unwrap();
    let mut helper = Helper::start(Some(base.path()));
    helper.initialize();
    let mut asked = |name: &str, arguments: Value| {
        let params = json!({"name": name, "arguments": arguments});
        let result = helper.ask("tools/call", params);
        result["structuredContent"]["asked"]
            .as_str()
            .unwrap_or_else(|| panic!("{result}"))
            .to_owned()
    };
    let searched = asked("search_records", json!({"record_type": "ARMO"}));
    assert!(searched.contains(r#"text: "", plugin: None"#), "{searched}");
    assert!(searched.contains("limit: 50, offset: 0"), "{searched}");
    let record = json!({"plugin": "a.esp", "form_id": "800"});
    let read = asked("read_record", record.clone());
    assert!(read.starts_with("ReadRecord") && read.contains("800"));
    assert!(asked("find_references", record).starts_with("FindReferences"));
    let contents = asked("plugin_contents", json!({"plugin": "a.esp"}));
    assert_eq!(contents, r#"PluginContents { plugin: "a.esp" }"#);
    assert_eq!(asked("list_suggestions", json!({})), "ListSuggestions");
    let copied = asked(
        "suggest_copy",
        json!({"reason": "why", "from": "a.esp", "into": "b.esp", "new_plugin": true,
            "records": [{"form_id": "800", "new_editor_id": "B"}]}),
    );
    assert!(
        copied.contains(r#"records: [("800", Some("B"))]"#),
        "{copied}"
    );
    assert!(copied.contains("new_plugin: true, light: true, overrides: false"));
    let suggested = asked(
        "suggest_changes",
        json!({"reason": "why", "changes": [
            {"plugin": "a.esp", "form_id": "800", "field": "DATA", "part": "Weight", "value": "2"},
            {"plugin": "a.esp", "form_id": "800", "field": "KWDA", "action": "add",
                "record": {"plugin": "b.esm", "form_id": "900"}},
        ]}),
    );
    assert!(suggested.contains(r#"reason: "why""#), "{suggested}");
    assert!(
        suggested.contains(r#"part: Some("Weight"), action: Set, value: Some("2"), record: None"#)
    );
    assert!(
        suggested
            .contains(r#"action: Add, value: None, record: Some(LinkedRecord { plugin: "b.esm""#)
    );
    helper.finish();
}
