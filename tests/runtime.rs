//! Exercise the actual stdio server, handoffs and recovery without accounts or the network.
use serde_json::{Value as V, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Output, Stdio},
    time::Duration,
};

const BIN: &str = env!("CARGO_BIN_EXE_righty");
const CFG: &str = r#"
[righty]
auto_update=false
[bots.a]
name="A"
provider="codex"
instructions="original"
[bots.b]
name="B"
provider="agy"
instructions="other"
[bots.c]
name="C"
provider="grok"
instructions="third"
[squads.desk]
name="Desk"
members=["a","b","c"]
max_handoffs=3
instructions="Leader only.\n## @a\ncustom-A\n## @b\ncustom-B"
"#;
const REVIEW: &str = r#"
[drafts.desk]
wechat=["article.html","cover.png"]
[publishing.desk]
redig="https://redig.ai/articles/"
[squads.desk.required_files]
redig=["articles/*/index.html","redig-entry.html"]
"#;
struct Env {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}
impl Env {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let x = Self {
            root: temp.path().canonicalize().unwrap(),
            _tmp: temp,
        };
        x.config(CFG);
        x.script(
            "codex",
            r#"echo "$@" > flags
while [ "$1" != "-o" ]; do shift; done
cat > "$2"
echo '{"type":"turn.completed"}'"#,
        );
        x.script(
            "agy",
            r#"cat > input
echo '{"event":"step_update","step_update":{"conversation_id":"123"}}'
echo '{"event":"result","result":{"status":"SUCCESS","response":"yes","model":"actual"}}'
echo '{"event":"cleanup"}'"#,
        );
        x.script(
            "grok",
            r#"echo "$@" > flags
echo '{"subtype":"success","result":"ok","modelUsage":{"grok":{}}}'"#,
        );
        x
    }
    fn cfg(&self) -> PathBuf {
        self.root.join(".config/righty/bots.toml")
    }
    fn config(&self, s: &str) {
        fs::create_dir_all(self.cfg().parent().unwrap()).unwrap();
        fs::write(self.cfg(), s).unwrap()
    }
    fn script(&self, name: &str, s: &str) {
        let p = self.root.join(name);
        fs::write(&p, format!("#!/bin/sh\nset -eu\n{s}\n")).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn cmd(&self, program: impl AsRef<Path>) -> Command {
        let mut c = Command::new(program.as_ref());
        c.current_dir(&self.root)
            .env_clear()
            .env("HOME", &self.root)
            .env("PATH", format!("{}:/usr/bin:/bin", self.root.display()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }
    fn run(&self, args: &[&str]) -> Output {
        self.cmd(BIN).args(args).output().unwrap()
    }
    fn execute(&self, referral: &V) -> Output {
        let args = referral["argv"].as_array().unwrap();
        let mut p = self
            .cmd(args[0].as_str().unwrap())
            .args(args[1..].iter().map(|s| s.as_str().unwrap()))
            .spawn()
            .unwrap();
        p.stdin
            .take()
            .unwrap()
            .write_all(referral["stdin"].to_string().as_bytes())
            .ok();
        p.wait_with_output().unwrap()
    }
    fn task(&self, id: &str, text: &str) -> V {
        let output = self.execute(&json!({"argv":[BIN,"run-write",id],"stdin":{"task":text}}));
        parse(&output)
    }
    fn server(&self, role: &str) -> Server {
        let mut child = self.cmd(BIN).args(["serve", role]).spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut s = Server {
            child,
            out,
            id: 0,
            dir: self.root.clone(),
            key: role.into(),
            run: V::Null,
        };
        let init=s.rpc("initialize",json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
        assert_eq!(
            init["result"]["serverInfo"]["version"],
            env!("CARGO_PKG_VERSION"),
            "{init}"
        );
        writeln!(
            s.child.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        s
    }
    fn desk(&self) -> Server {
        let mut s = self.server("desk");
        let start = s.ok("run", json!({"task":"goal"}));
        s.run = start["run_id"].clone();
        s
    }
    fn review(&self) -> Server {
        self.config(&format!("{CFG}{REVIEW}"));
        let mut s = self.desk();
        let a = s.single(0, "a");
        assert!(self.execute(&a).status.success());
        s
    }
    fn mock_codex(&self) {
        self.script(
            "codex",
            r#"echo "$@" >> calls
case "$*" in
  "plugin marketplace list "*) echo '{"marketplaces":[]}' ;;
  "plugin list "*) echo '{"installed":[]}' ;;
  *) echo '{}' ;;
esac"#,
        );
    }
}
fn parse(o: &Output) -> V {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("{o:?}"))
}
struct Server {
    child: Child,
    out: BufReader<ChildStdout>,
    id: u64,
    dir: PathBuf,
    key: String,
    run: V,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Server {
    fn rpc(&mut self, method: &str, params: V) -> V {
        self.id += 1;
        writeln!(
            self.child.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params})
        )
        .unwrap();
        loop {
            let mut line = String::new();
            assert!(self.out.read_line(&mut line).unwrap() > 0, "server closed");
            let r: V = serde_json::from_str(&line).unwrap();
            if r["id"] == self.id {
                return r;
            }
        }
    }
    fn call(&mut self, action: &str, mut args: V) -> V {
        if !action.starts_with("assign") && args["cwd"].is_null() {
            args["cwd"] = json!(self.dir);
        }
        if !self.run.is_null() && !matches!(action, "run" | "recent") {
            args["run_id"] = self.run.clone()
        }
        self.rpc(
            "tools/call",
            json!({"name":format!("{action}_{}",self.key.replace('-',"_")),"arguments":args}),
        )
    }
    fn ok(&mut self, action: &str, args: V) -> V {
        let reply = self.call(action, args);
        assert!(
            reply["error"].is_null() && reply["result"]["isError"] != true,
            "{reply}"
        );
        reply["result"]["structuredContent"].clone()
    }
    fn err(&mut self, action: &str, args: V) {
        let r = self.call(action, args);
        assert!(
            r["result"]["isError"] == true || !r["error"].is_null(),
            "{r}"
        )
    }
    fn single(&mut self, rev: u64, id: &str) -> V {
        self.ok("assign", json!({"member":id,"task":"do","revision":rev}))
    }
    fn batch(&mut self, rev: u64) -> V {
        self.ok("assign_parallel",json!({"assignments":[{"member":"a","task":"do"},{"member":"b","task":"do"}],"revision":rev}))
    }
    fn status(&mut self) -> V {
        self.ok("status", json!({"details":true}))
    }
    fn submit(&mut self) -> V {
        for f in [
            "article.html",
            "cover.png",
            "articles/example/index.html",
            "redig-entry.html",
        ] {
            let p = self.dir.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, "test").unwrap()
        }
        self.ok("submit_review",json!({"revision":1,"title":"test","files":["article.html","cover.png","articles/example/index.html","redig-entry.html"]}))
    }
    fn approved(&mut self) {
        let r = self.submit();
        self.ok("approve",json!({"revision":2,"version":1,"sha256":r["latest"]["sha256"],"user_message":"ship","channels":["redig"]}));
    }
}
#[test]
fn solo_host_and_squad_scope() {
    let x = Env::new();
    let a = x.server("a").ok("run", json!({"task":"hi"}));
    assert_eq!(a["status"], "requires_host_execution");
    let mut s = x.desk();
    let r = s.single(0, "a");
    x.config(&CFG.replace("original", "changed"));
    for (h, team) in [(a, false), (r, true)] {
        let v = parse(&x.execute(&h));
        let text = v["text"].as_str().unwrap();
        assert!(
            text.contains("changed") && !text.contains("custom-B") && !text.contains("Leader only")
        );
        assert_eq!(text.contains("custom-A"), team);
    }
}
#[test]
fn config_reload_and_bad_provider() {
    let x = Env::new();
    let mut s = x.server("a");
    x.config(&CFG.replace("codex", "invalid"));
    s.err("run", json!({"task":"hi"}));
    x.config(CFG);
    s.ok("run", json!({"task":"hi"}));
}
#[test]
fn roots_and_symlinks() {
    let x = Env::new();
    let mut s = x.server("a");
    std::os::unix::fs::symlink("/", x.root.join("escape")).unwrap();
    for dir in ["/", "../", x.root.join("escape").to_str().unwrap()] {
        s.err("run", json!({"task":"test","cwd":dir}))
    }
}
#[test]
fn explicit_read_only() {
    let x = Env::new();
    x.config(&CFG.replacen("instructions=", "sandbox='read-only'\ninstructions=", 3));
    let mut s = x.desk();
    let out = s.batch(0);
    assert_eq!(out["completed_handoffs"], 2);
    assert!(
        fs::read_to_string(x.root.join("flags"))
            .unwrap()
            .contains("--sandbox read-only")
    );
    let mut c = x.server("c");
    assert_eq!(c.ok("run", json!({"task":"go"}))["text"], "ok");
    assert!(
        fs::read_to_string(x.root.join("flags"))
            .unwrap()
            .contains("--permission-mode plan")
    )
}
#[test]
fn default_models_and_cli_flags() {
    let x = Env::new();
    x.config(include_str!("../righty/defaults.toml"));
    x.mock_codex();
    assert!(x.run(&["sync"]).status.success());
    fs::copy(x.root.join("codex"), x.root.join("fake")).unwrap();
    x.script("codex",r#"echo "$@" > flags;while [ "$1" != "-o" ]; do shift; done;cat > "$2";echo '{"type":"turn.completed"}'"#);
    for (id, effort) in [("architect", "max"), ("coder", "high")] {
        assert_eq!(x.task(id, "test")["status"], "completed");
        let flags = fs::read_to_string(x.root.join("flags")).unwrap();
        assert!(
            flags.contains("--dangerously-bypass-approvals-and-sandbox")
                && flags.contains("gpt-6.3-astra")
                && flags.contains(effort)
        );
    }
}
#[test]
fn agy_stdin_events_and_private_diagnostics() {
    let x = Env::new();
    let body = "message\n".repeat(40000);
    let r = x.task("b", &body);
    assert_eq!(r["reported_model"], "actual");
    assert_eq!(r["conversation_id"], "123");
    assert_eq!(r["text"], "yes");
    let lines = fs::read_to_string(x.root.join("input")).unwrap();
    assert_eq!(lines.lines().count(), 1);
    let p: V = serde_json::from_str(&lines).unwrap();
    assert!(p["message"]["content"].as_str().unwrap().ends_with(&body));
    let status = parse(&x.run(&["status", r["run_id"].as_str().unwrap()]));
    assert!(status["text"].is_null() && !status.to_string().contains("message"));
}
#[test]
fn agy_permission_denial() {
    let x = Env::new();
    for code in [0, 1] {
        x.script("agy",&format!(r#"echo '{{"status":"SUCCESS","response":"","denied_actions":[{{"action":"command","display_name":"PRIVATE"}}]}}';exit {code}"#));
        let v = x.task("b", "hi");
        assert_eq!(v["error_kind"], "permission_denied");
        assert!(!v.to_string().contains("PRIVATE"));
    }
}
#[test]
fn stderr_or_failed_event() {
    let x = Env::new();
    x.script("codex", "echo usage;echo 'bad option' >&2;exit 1");
    assert!(
        x.task("a", "go")["error"]
            .as_str()
            .unwrap()
            .contains("bad option")
    );
    x.script(
        "codex",
        r#"echo '{"type":"turn.failed","error":{"message":"rejected"}}'"#,
    );
    assert!(
        x.task("a", "go")["error"]
            .as_str()
            .unwrap()
            .contains("rejected")
    );
}
#[test]
fn idle_timeout_ignores_stderr() {
    let x = Env::new();
    x.config(&CFG.replace("original\"", "original\"\nidle_timeout=1"));
    x.script("codex", "while true; do echo err >&2; sleep 0.1; done");
    assert_eq!(x.task("a", "go")["timeout_kind"], "idle")
}
#[test]
fn total_timeout_with_progress() {
    let x = Env::new();
    x.config(&CFG.replace("original\"", "original\"\ntimeout=1"));
    x.script(
        "codex",
        r#"while true;do echo '{"type":"update"}';sleep 0.1;done"#,
    );
    assert_eq!(x.task("a", "go")["timeout_kind"], "total")
}
#[test]
fn multi_process_overlap_and_replay() {
    let x = Env::new();
    let mut s = x.desk();
    for (exe, other) in [("codex", "agy"), ("agy", "codex")] {
        let code = fs::read_to_string(x.root.join(exe)).unwrap();
        x.script(exe,&format!("touch {exe}.ready; for n in $(seq 1 100); do test ! -f {other}.ready || break; sleep .02; done; test -f {other}.ready\n{code}"));
    }
    let a = s.batch(0);
    assert_eq!(a, s.batch(0));
    assert_eq!(a["revision"], 2);
    let result = parse(&x.execute(&a));
    assert_eq!(result["completed_handoffs"], 2, "{result}");
    assert_eq!(result["results"][0]["bot"], "a");
    assert_eq!(result["results"][1]["bot"], "b");
    assert!(!x.execute(&a).status.success());
    assert_eq!(s.batch(0)["remaining_handoffs"], 1);
    s.err("assign_parallel",json!({"revision":2,"assignments":[{"member":"a","task":"count"},{"member":"b","task":"check"}]}));
}
#[test]
fn cancel_idempotent() {
    let x = Env::new();
    let mut s = x.desk();
    let a = s.batch(0);
    for rev in [0, 1, 3] {
        s.err("cancel_pending", json!({"revision":rev,"reason":"stop"}));
    }
    let req = json!({"revision":2,"reason":"stop"});
    let r = s.ok("cancel_pending", req.clone());
    assert_eq!(s.ok("cancel_pending", req), r);
    assert_eq!(r["failed_attempts"], 2);
    assert_eq!(r["remaining_handoffs"], 3);
    assert!(!x.execute(&a).status.success())
}
#[test]
fn parallel_retry_and_fallback() {
    let x = Env::new();
    x.script("codex", "exit 1");
    let mut s = x.desk();
    let result = parse(&x.execute(&s.batch(0)));
    assert_eq!(result["status"], "blocked");
    assert_eq!(result["remaining_handoffs"], 2);
    assert_eq!(result["fallback_allowed"], false);
    s.err("finish", json!({"revision":2,"result":"early"}));
    s.err("assign", json!({"revision":2,"member":"b","task":"do"}));
    assert_eq!(
        parse(&x.execute(&s.single(2, "a")))["fallback_allowed"],
        true
    );
    s.err(
        "record_fallback",
        json!({"member":"b","revision":3,"result":"wrong"}),
    );
    let req = json!({"member":"a","revision":3,"result":"substitute"});
    let r = s.ok("record_fallback", req.clone());
    assert_eq!(r, s.ok("record_fallback", req));
    assert_eq!(r["remaining_handoffs"], 2);
    assert_eq!(s.status()["attempts"][1]["text"], "yes");
    assert_eq!(
        s.ok("finish", json!({"revision":4,"result":"ready"}))["status"],
        "completed"
    )
}
#[test]
fn two_failures_recover_independently() {
    let x = Env::new();
    x.script("codex", "exit 1");
    x.script("agy", "exit 1");
    let mut s = x.desk();
    for rev in [0, 2] {
        let _ = x.execute(&s.batch(rev));
    }
    for (id, rev, status) in [("a", 4, "blocked"), ("b", 5, "ready")] {
        assert_eq!(
            s.ok(
                "record_fallback",
                json!({"revision":rev,"member":id,"result":"done"})
            )["status"],
            status
        )
    }
}
#[test]
fn draft_only_and_approval() {
    let x = Env::new();
    let mut s = x.review();
    let v = s.submit();
    let r = s.ok(
        "check_draft",
        json!({"version":1,"revision":2,"channel":"wechat"}),
    );
    assert_eq!(r["publish_allowed"], false);
    assert_eq!(r["action"], "save_draft_only");
    s.err("approve",json!({"revision":2,"version":1,"sha256":v["latest"]["sha256"],"channels":["wechat"],"user_message":"publish"}));
    s.err(
        "begin_publish",
        json!({"version":1,"revision":2,"channel":"wechat"}),
    );
}
#[test]
fn delivery_tamper_and_revise() {
    let x = Env::new();
    let mut s = x.review();
    s.approved();
    fs::write(x.root.join("article.html"), "changed").unwrap();
    s.err(
        "begin_publish",
        json!({"version":1,"revision":3,"channel":"redig"}),
    );
    let r = s.ok(
        "revise",
        json!({"version":1,"revision":3,"feedback":"update"}),
    );
    assert_eq!(r["remaining_handoffs"], 3);
    assert_eq!(r["status"], "revising");
}
#[test]
fn reservation_reconciliation() {
    let x = Env::new();
    let mut s = x.review();
    s.approved();
    let r = s.ok(
        "begin_publish",
        json!({"revision":3,"version":1,"channel":"redig"}),
    );
    let mut call = json!({"version":1,"revision":4,"channel":"redig","publication_id":r["reservation"]["id"],"outcome":"unknown","evidence":"connection closed"});
    s.ok("record_publish", call.clone());
    s.err(
        "begin_publish",
        json!({"revision":5,"version":1,"channel":"redig"}),
    );
    call["outcome"] = json!("published");
    call["revision"] = json!(5);
    call["evidence"] = json!("https://redig.ai/articles/../bad");
    s.err("record_publish", call.clone());
    call["evidence"] = json!("https://redig.ai/articles/example/");
    assert_eq!(s.ok("record_publish", call)["status"], "published");
}
#[test]
fn install_preserves_files_and_uses_binary() {
    let x = Env::new();
    x.mock_codex();
    let p = x.root.join(".config/righty/instructions/wechat-article.md");
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, "personal").unwrap();
    let r = x.run(&["install"]);
    assert!(r.status.success(), "{r:?}");
    let exe = x.root.join(".local/bin/righty");
    let mcp = fs::read_to_string(x.root.join(".local/share/righty/plugins/a/.mcp.json")).unwrap();
    assert!(mcp.contains(exe.to_str().unwrap()) && !mcp.contains("python"));
    assert_eq!(fs::read_to_string(&p).unwrap(), "personal");
    assert_eq!(fs::read_to_string(x.cfg()).unwrap(), CFG);
    assert!(x.cmd(&exe).arg("uninstall").status().unwrap().success());
    assert!(x.cfg().is_file());
    assert!(!exe.exists())
}
#[test]
fn cancel_kills_group() {
    let x = Env::new();
    x.script("codex", "echo $$ > pid.tmp; mv pid.tmp pid; sleep 15");
    let mut child = x.cmd(BIN).args(["run-write", "a"]).spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"task":"test"}"#)
        .unwrap();
    let pid = x.root.join("pid");
    for _ in 0..200 {
        if pid.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10))
    }
    let id: i32 = fs::read_to_string(pid).unwrap().trim().parse().unwrap();
    unsafe {
        libc::kill(child.id() as i32, libc::SIGTERM);
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(parse(&out)["status"], "interrupted");
    for _ in 0..100 {
        if unsafe { libc::kill(id, 0) } != 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(10))
    }
    panic!("worker survived cancellation")
}

#[test]
fn rollback_rejects_corrupted_backup() {
    let x = Env::new();
    x.mock_codex();
    assert!(x.run(&["install"]).status.success());
    let root = x.root.join(".local/share/righty/updates");
    fs::write(root.join("previous"), "untrusted").unwrap();
    fs::write(root.join("previous.sha256"), "00").unwrap();
    let exe = x.root.join(".local/bin/righty");
    let r = x.cmd(&exe).arg("rollback").output().unwrap();
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("backup hash mismatch"));
    assert!(x.cmd(&exe).arg("version").status().unwrap().success());
}
#[test]
fn manual_rollback_suppresses_failed_version() {
    use sha2::{Digest, Sha256};
    let x = Env::new();
    x.mock_codex();
    assert!(x.run(&["install"]).status.success());
    let root = x.root.join(".local/share/righty/updates");
    let old = b"#!/bin/sh\necho righty 0.1.0\n";
    fs::write(root.join("previous"), old).unwrap();
    fs::set_permissions(root.join("previous"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        root.join("previous.sha256"),
        format!("{:x}", Sha256::digest(old)),
    )
    .unwrap();
    let exe = x.root.join(".local/bin/righty");
    let r = x.cmd(&exe).arg("rollback").output().unwrap();
    assert!(r.status.success(), "{r:?}");
    assert_eq!(fs::read(exe).unwrap(), old);
    assert_eq!(
        fs::read_to_string(root.join("skip")).unwrap(),
        env!("CARGO_PKG_VERSION")
    );
}
#[test]
fn broken_sync_restores_installed_version() {
    let x = Env::new();
    fs::create_dir_all(x.root.join(".local/bin")).unwrap();
    x.script(".local/bin/righty", "echo righty 0.1.0");
    let root = x.root.join(".local/share/righty/updates");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("installed"), "0.1.0").unwrap();
    x.script("codex", "exit 1");
    let r = x.run(&["install"]);
    assert!(!r.status.success());
    assert!(
        String::from_utf8_lossy(&r.stderr).contains("restored previous version"),
        "{r:?}"
    );
    assert_eq!(fs::read_to_string(root.join("installed")).unwrap(), "0.1.0");
    assert_eq!(
        fs::read(x.root.join(".local/bin/righty")).unwrap(),
        fs::read(root.join("previous")).unwrap()
    );
}
#[test]
fn unmanaged_executable_is_preserved() {
    let x = Env::new();
    let exe = x.root.join(".local/bin/righty");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, "mine").unwrap();
    assert!(!x.run(&["install"]).status.success());
    assert_eq!(fs::read(exe).unwrap(), b"mine");
}
#[test]
fn invalid_configurations() {
    let x = Env::new();
    for invalid in [
        CFG.replace("auto_update=false", "update_interval='0h'"),
        CFG.replace("auto_update=false", "channel='daily'"),
        CFG.replace(
            "auto_update=false",
            "update_interval='18446744073709551615d'",
        ),
        CFG.replace("max_handoffs=3", "max_handoffs=13"),
        CFG.replace("max_handoffs=3", "max_handoffs=0"),
        CFG.replace("name=\"A\"", "name=\"b\""),
        CFG.replace("original", "@include missing.md"),
        CFG.replace("provider=\"codex\"", "provider='codex'\ntimeout=3601"),
        CFG.replace("provider=\"codex\"", "provider='codex'\nidle_timeout=0"),
        CFG.replace(
            "provider=\"codex\"",
            "provider='codex'\nexecutable='relative'",
        ),
        CFG.replace("\"a\",\"b\"", "\"a\",\"a\""),
        CFG.replace("\"a\",\"b\"", "\"z\",\"b\""),
        format!("{CFG}{}", REVIEW.replace("article.html", "../article.html")),
        format!("{CFG}{}", REVIEW.replace("https:", "http:")),
        format!("{CFG}{}", REVIEW.replace("wechat=", "redig=")),
    ] {
        x.config(&invalid);
        assert!(!x.run(&["list"]).status.success(), "{invalid}");
    }
}
#[test]
fn instruction_include_is_live_and_single_level() {
    let x = Env::new();
    x.config(&CFG.replace("original", "@include one.md"));
    let path = x.cfg().with_file_name("one.md");
    for val in ["first", "second"] {
        fs::write(&path, val).unwrap();
        assert!(x.task("a", "task")["text"].as_str().unwrap().contains(val));
    }
    for val in ["", "  ", "@include other.md"] {
        fs::write(&path, val).unwrap();
        assert!(!x.run(&["list"]).status.success());
    }
}

// Checkpoints created by the 0.1 Python dispatcher, with paths anonymized.
#[test]
fn resume_existing_single_and_parallel_assignments() {
    for (parallel, body) in [
        (false, include_str!("fixtures/single.json")),
        (true, include_str!("fixtures/parallel.json")),
    ] {
        let x = Env::new();
        let raw = body
            .replace("__PROJECT__", x.root.to_str().unwrap())
            .replace("__CFG__", x.cfg().to_str().unwrap());
        let state: V = serde_json::from_str(&raw).unwrap();
        let run = state["run_id"].as_str().unwrap();
        let dir = x.root.join(".local/state/righty/runs").join(run);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("state.json"), raw).unwrap();
        let mut s = x.server("desk");
        s.run = json!(run);
        let h = if parallel {
            s.batch(0)
        } else {
            s.single(0, "a")
        };
        assert_eq!(h["argv"][0], BIN);
        let r = x.execute(&h);
        assert!(r.status.success(), "{r:?}");
        assert_eq!(
            s.status()["completed_handoffs"],
            if parallel { 2 } else { 1 }
        );
        assert!(!x.execute(&h).status.success());
    }
}

#[test]
fn interrupted_batch_preserves_completed_member() {
    let x = Env::new();
    let mut s = x.desk();
    let h = s.batch(0);
    let path = x
        .root
        .join(".local/state/righty/runs")
        .join(s.run.as_str().unwrap())
        .join("state.json");
    let mut state: V = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["status"] = json!("running");
    state["parallel_start"] = json!(0);
    state["attempts"][0]["status"] = json!("completed");
    state["attempts"][0]["text"] = json!("saved");
    state["attempts"][1]["status"] = json!("running");
    fs::write(path, state.to_string()).unwrap();
    assert!(!x.execute(&h).status.success());
    let snap = s.status();
    assert_eq!(snap["attempts"][0]["text"], "saved");
    assert_eq!(snap["attempts"][1]["status"], "interrupted");
    assert_eq!(snap["remaining_handoffs"], 2);
    s.err("assign", json!({"revision":2,"task":"do","member":"a"}));
    assert!(x.execute(&s.single(2, "b")).status.success());
    assert_eq!(s.status()["status"], "ready");
}
#[test]
fn concurrent_install_waits_for_workers() {
    let x = Env::new();
    x.mock_codex();
    assert!(x.run(&["install"]).status.success());
    let file = fs::File::open(x.root.join(".local/share/righty/activity.lock")).unwrap();
    file.lock_shared().unwrap();
    let mut child = x.cmd(BIN).arg("install").spawn().unwrap();
    std::thread::sleep(Duration::from_millis(150));
    assert!(child.try_wait().unwrap().is_none());
    file.unlock().unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn installed_defaults_and_squad_tools() {
    let x = Env::new();
    x.mock_codex();
    fs::remove_file(x.cfg()).unwrap();
    assert!(x.run(&["install"]).status.success());
    let mut s = x.server("wechat-article");
    let tools = s.rpc("tools/list", json!({}));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 14);
    let r = s.ok("run", json!({"task":"plan"}));
    assert_eq!(r["leader"], "current Codex session");
    assert!(
        r["system_prompt"]
            .as_str()
            .unwrap()
            .contains("Never click Publish")
    );
    assert_eq!(
        r["draft_only"]["wechat"],
        json!(["article.html", "cover.png"])
    );
    assert_eq!(r["channels"]["redig"], "https://redig.ai/articles/");
    assert!(
        r["instructions"]
            .as_str()
            .unwrap()
            .contains("任何正式发表均由用户本人操作")
    );
    assert!(
        !r["roster"]["reviewer"]["role"]
            .as_str()
            .unwrap()
            .contains("redig.ai")
    );
    let studio = x.server("studio").rpc("tools/list", json!({}));
    assert_eq!(studio["result"]["tools"].as_array().unwrap().len(), 13);
    let solo = x.server("architect").rpc("tools/list", json!({}));
    assert_eq!(solo["result"]["tools"].as_array().unwrap().len(), 1);
}
#[test]
fn prior_permission_for_draft_channel_is_revoked() {
    let x = Env::new();
    let mut s = x.review();
    s.approved();
    let path = x
        .root
        .join(".local/state/righty/runs")
        .join(s.run.as_str().unwrap())
        .join("state.json");
    let mut state: V = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state["versions"][0]["publications"]["wechat"] = json!({"status":"unknown","attempts":[]});
    state["status"] = json!("publishing");
    fs::write(&path, state.to_string()).unwrap();
    let snap = s.status();
    assert_eq!(
        snap["latest"]["publications"]["wechat"]["status"],
        "revoked"
    );
    assert_eq!(snap["revision"], 4);
    assert_eq!(s.status()["revision"], 4);
    s.err(
        "begin_publish",
        json!({"version":1,"revision":4,"channel":"wechat"}),
    );
}
#[test]
fn missing_reviewed_files_block_approval() {
    let x = Env::new();
    let mut s = x.review();
    fs::write(x.root.join("article.html"), "article").unwrap();
    let r = s.ok(
        "submit_review",
        json!({"revision":1,"title":"title","files":["article.html"]}),
    );
    s.err(
        "check_draft",
        json!({"version":1,"revision":2,"channel":"wechat"}),
    );
    s.err("approve",json!({"revision":2,"version":1,"sha256":r["latest"]["sha256"],"user_message":"ship","channels":["redig"]}));
    assert_eq!(s.status()["status"], "awaiting_review");
}
#[test]
fn regular_squad_finish_is_idempotent() {
    let x = Env::new();
    let mut s = x.desk();
    s.err("finish", json!({"revision":0,"result":"done"}));
    assert!(x.execute(&s.single(0, "a")).status.success());
    for _ in 0..2 {
        let r = s.ok("finish", json!({"revision":1,"result":"done"}));
        assert_eq!(r["status"], "completed");
    }
    s.err("finish", json!({"revision":1,"result":"other"}));
    s.err("assign", json!({"revision":1,"member":"a","task":"more"}));
}
#[test]
fn large_input_output_and_cleanup_events() {
    let x = Env::new();
    x.script(
        "agy",
        r#"cat > input
head -c 200000 /dev/zero | tr '\000' a >&2
printf '{"event":"result","result":{"status":"SUCCESS","response":"'
head -c 200000 /dev/zero | tr '\000' a
echo '"}}'
echo '{"event":"cleanup"}'"#,
    );
    let r = x.task("b", &"multiline\nexample".repeat(10000));
    assert_eq!(r["text"].as_str().unwrap().len(), 200000);
    let input = fs::read_to_string(x.root.join("input")).unwrap();
    assert_eq!(input.lines().count(), 1);
    assert!(input.len() > 170000);
}
#[test]
fn recursive_workers_cannot_delegate() {
    let x = Env::new();
    let mut child = x
        .cmd(BIN)
        .env("RIGHTY_CHILD", "1")
        .args(["run-write", "a"])
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"task":"again"}"#)
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(!x.root.join("flags").exists());
}

// Cover the independent rollout of --json on marketplace list, plugin list,
// and mutation subcommands. The marketplace root intentionally contains spaces.
#[test]
fn text_only_codex_sync_doctor_and_remove() {
    let x = Env::new();
    x.script(
        "codex",
        r#"echo "$*" >> calls
case "$*" in
  "plugin marketplace list --json"|"plugin list --marketplace righty --json")
    echo "error: unexpected argument '--json' found" >&2; exit 2 ;;
  *--json*) exit 3 ;;
  "plugin marketplace list")
    if test -f added; then
      printf 'MARKETPLACE  ROOT\nrighty       %s/righty\n' "$XDG_DATA_HOME"
    else echo 'No plugin marketplaces in scope.'; fi ;;
  "plugin marketplace add "*) touch added ;;
  "plugin list --marketplace righty")
    echo 'Marketplace `righty`'
    echo "$XDG_DATA_HOME/righty/.agents/plugins/marketplace.json"
    echo 'PLUGIN   STATUS   VERSION   PATH'
    echo 'a@righty installed, enabled  0.1.0  /some/path'
    echo 'b@righty installed, disabled 0.1.0  /some/path'
    echo 'c@righty not installed  /some/path'
    echo 'desk@righty (installed, enabled)' ;;
  "plugin add "*|"plugin remove "*|"plugin marketplace remove righty") echo 'OK' ;;
  *) exit 4 ;;
esac"#,
    );
    let invoke = |op: &str| {
        let result = x
            .cmd(BIN)
            .env("XDG_DATA_HOME", x.root.join("My Data"))
            .arg(op)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    invoke("sync");
    invoke("sync");
    let report = invoke("doctor");
    assert!(
        report.contains("a@righty: enabled") && report.contains("b@righty: missing or disabled")
    );
    invoke("uninstall");
    let calls = fs::read_to_string(x.root.join("calls")).unwrap();
    assert_eq!(calls.matches("plugin marketplace add ").count(), 1);
    assert_eq!(calls.matches("plugin remove a@righty").count(), 1);
    assert!(!calls.contains("plugin remove c@righty"));
}

#[test]
fn mixed_codex_support_and_failure_diagnostics() {
    let x = Env::new();
    x.script(
        "codex",
        r#"echo "$*" >> calls
case "$*" in
  "plugin marketplace list --json") echo "error: unexpected argument '--json' found" >&2; exit 2 ;;
  "plugin marketplace list") printf 'righty\t%s/.local/share/righty\n' "$HOME" ;;
  "plugin list --marketplace righty --json") echo '{"installed":[]}' ;;
  "plugin add a@righty") echo 'permission denied' >&2; exit 1 ;;
  *) exit 99 ;;
esac"#,
    );
    let output = x.run(&["sync"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("permission denied"));
    let calls = fs::read_to_string(x.root.join("calls")).unwrap();
    assert_eq!(calls.lines().count(), 4);
    assert_eq!(calls.matches("plugin add a@righty").count(), 1);
}

#[test]
fn marketplace_error_must_not_fall_back_or_overwrite_other_registration() {
    let x = Env::new();
    x.script(
        "codex",
        r#"echo "$*" >> calls
echo 'failed to load configuration' >&2
exit 1"#,
    );
    assert!(!x.run(&["sync"]).status.success());
    assert_eq!(
        fs::read_to_string(x.root.join("calls"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    x.script(
        "codex",
        r#"case "$*" in
  *--json) echo "error: unexpected argument '--json' found" >&2; exit 2 ;;
  "plugin marketplace list") printf 'righty\t%s\n' "$HOME" ;;
  *) touch mutated ;;
esac"#,
    );
    let output = x.run(&["sync"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("another Righty marketplace"));
    assert!(!x.root.join("mutated").exists());
}
