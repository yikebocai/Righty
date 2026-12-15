use crate::*;
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::Instant,
};

const LIMIT: usize = 16 * 1024 * 1024;

fn command(
    b: &Bot,
    dir: &Path,
    tmp: &Path,
    prompt: &str,
    log: &Path,
) -> Result<(tokio::process::Command, Vec<u8>)> {
    let mut cmd = tokio::process::Command::new(if b.executable.is_empty() {
        &b.provider
    } else {
        &b.executable
    });
    let model = |cmd: &mut tokio::process::Command| {
        if !b.model.is_empty() {
            cmd.args(["--model", &b.model]);
        }
    };
    let input = match b.provider.as_str() {
        "agy" => {
            if b.sandbox.is_some() {
                cmd.args(["--mode", "plan", "--sandbox"]);
            } else {
                cmd.arg("--dangerously-skip-permissions");
            }
            model(&mut cmd);
            if !b.effort.is_empty() {
                cmd.args(["--effort", &b.effort]);
            }
            cmd.args([
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--log-file",
            ])
            .arg(log)
            .arg("--add-dir")
            .arg(dir)
            .arg("--print-timeout")
            .arg(format!("{}s", b.timeout));
            format!("{}\n", json!({"event":"user","message":{"content":prompt}})).into_bytes()
        }
        "grok" => {
            if b.sandbox.is_some() {
                cmd.args(["--permission-mode", "plan", "--sandbox", "enabled"]);
            } else {
                cmd.args([
                    "--permission-mode",
                    "bypassPermissions",
                    "--sandbox",
                    "disabled",
                ]);
            }
            cmd.arg("--no-subagents");
            model(&mut cmd);
            if !b.effort.is_empty() {
                cmd.args(["--reasoning-effort", &b.effort]);
            }
            write(&tmp.join("prompt"), prompt)?;
            cmd.args(["--output-format", "json", "--prompt-file"])
                .arg(tmp.join("prompt"));
            vec![]
        }
        "codex" => {
            cmd.args(["exec", "-C"]).arg(dir).args([
                "--ephemeral",
                "--skip-git-repo-check",
                "--disable",
                "plugins",
                "--disable",
                "apps",
            ]);
            if let Some(mode) = &b.sandbox {
                cmd.args(["-c", "approval_policy=\"never\"", "--sandbox", mode]);
            } else {
                cmd.arg("--dangerously-bypass-approvals-and-sandbox");
            }
            model(&mut cmd);
            if !b.effort.is_empty() {
                cmd.arg("-c")
                    .arg(format!("model_reasoning_effort=\"{}\"", b.effort));
            }
            cmd.args(["--json", "-o"]).arg(tmp.join("final")).arg("-");
            prompt.as_bytes().to_vec()
        }
        _ => bail!("unknown provider"),
    };
    cmd.current_dir(dir)
        .env("RIGHTY_CHILD", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .process_group(0);
    Ok((cmd, input))
}

struct Group(i32);
impl Drop for Group {
    fn drop(&mut self) {
        // Children may hold pipes open even if the CLI leader already exited.
        if self.0 > 1 {
            unsafe {
                if libc::kill(-self.0, libc::SIGTERM) == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    libc::kill(-self.0, libc::SIGKILL);
                }
            }
        }
    }
}
struct Progress {
    path: PathBuf,
    info: V,
    start: Instant,
    last: Instant,
    saved: Instant,
}
impl Progress {
    fn store(&mut self) -> Result<()> {
        self.info["elapsed_seconds"] = json!(self.start.elapsed().as_secs_f64());
        self.info["idle_seconds"] = json!(self.last.elapsed().as_secs_f64());
        self.saved = Instant::now();
        save(&self.path, &self.info)
    }
    fn event(&mut self, e: &V) {
        self.info["events"] = json!(self.info["events"].as_u64().unwrap_or(0) + 1);
        if let Some(t) = e["event"].as_str().or(e["type"].as_str()) {
            self.info["last_event"] = json!(t.chars().take(80).collect::<String>())
        }
        let step = &e["step_update"];
        for k in ["step_index", "step_type", "state", "tool_name"] {
            if step[k].is_number() {
                self.info[k] = step[k].clone()
            } else if let Some(v) = step[k].as_str() {
                self.info[k] = json!(v.chars().take(120).collect::<String>())
            }
        }
        for obj in [e, &e["result"], step] {
            if let Some(id) = obj["conversation_id"].as_str() {
                self.info["conversation_id"] = json!(id.chars().take(128).collect::<String>())
            }
        }
        if let Some(m) = e["init"]["model"].as_str() {
            self.info["reported_model"] = json!(m.chars().take(128).collect::<String>())
        }
    }
}
impl Drop for Progress {
    fn drop(&mut self) {
        if self.info["status"] == "running" {
            self.info["status"] = json!("interrupted");
            self.info["finished_at"] = json!(now());
            let _ = self.store();
        }
    }
}

#[derive(Default)]
struct Output {
    result: V,
    done: bool,
    failed: bool,
    invalid: bool,
    diagnostic: String,
}
impl Output {
    fn consume(&mut self, p: &mut Progress, line: &[u8], provider: &str) {
        if line.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        let Ok(e) = serde_json::from_slice::<V>(line) else {
            self.invalid = true;
            return;
        };
        if !e.is_object() {
            self.invalid = true;
            return;
        }
        p.event(&e);
        match provider {
            "agy" if e["event"] == "result" => self.result = e["result"].clone(),
            "agy" if e.get("event").is_none() && e["status"].is_string() => self.result = e,
            "codex" => match e["type"].as_str() {
                Some("turn.completed") => self.done = true,
                Some("turn.failed" | "error") => {
                    self.failed |= e["type"] == "turn.failed";
                    self.diagnostic = e["error"]["message"]
                        .as_str()
                        .or(e["message"].as_str())
                        .or(e["error"].as_str())
                        .unwrap_or("Codex failed")
                        .chars()
                        .take(500)
                        .collect()
                }
                _ => {}
            },
            "grok" => self.result = e,
            _ => {}
        }
    }
    fn answer(
        &self,
        p: &mut Progress,
        b: &Bot,
        tmp: &Path,
        ok: bool,
        stderr: &[u8],
    ) -> Result<String> {
        let r = &self.result;
        if b.provider == "agy"
            && (!ok
                || r["status"] != "SUCCESS"
                || r["response"].as_str().unwrap_or("").trim().is_empty())
            && let Some(denied) = r["denied_actions"].as_array().filter(|v| !v.is_empty())
        {
            p.info["error_kind"] = json!("permission_denied");
            let names: Vec<_> = denied
                .iter()
                .filter_map(|a| a["action"].as_str())
                .filter(|n| {
                    n.len() <= 64 && n.chars().all(|c| c.is_alphanumeric() || "_.-".contains(c))
                })
                .collect();
            bail!(
                "Antigravity denied {}. Check CLI permissions.",
                names.join(", ")
            )
        }
        if !ok || self.failed {
            let err = String::from_utf8_lossy(stderr);
            let message = if !self.diagnostic.is_empty() {
                &self.diagnostic
            } else {
                r["error"]
                    .as_str()
                    .or(r["result"].as_str())
                    .or(err.trim().lines().last())
                    .unwrap_or("no diagnostic")
            };
            bail!(
                "{} failed: {}",
                b.provider,
                message.chars().take(500).collect::<String>()
            )
        }
        ensure!(!self.invalid, "CLI emitted invalid JSON on stdout");
        if let Some(m) = r["model"].as_str() {
            p.info["reported_model"] = json!(m)
        } else if let Some(map) = r["modelUsage"].as_object().filter(|m| m.len() == 1) {
            p.info["reported_model"] = json!(map.keys().next())
        }
        let text = match b.provider.as_str() {
            "codex" => {
                ensure!(self.done, "Codex did not report a completed turn");
                let file = tmp.join("final");
                ensure!(
                    fs::metadata(&file)?.len() <= LIMIT as u64,
                    "result exceeds 16 MiB"
                );
                fs::read_to_string(file)?
            }
            "agy" => {
                ensure!(
                    r["status"] == "SUCCESS",
                    "Antigravity: {}",
                    r["error"].as_str().unwrap_or("no successful final result")
                );
                get(r, "response")?.to_owned()
            }
            _ => {
                ensure!(
                    r["subtype"] == "success" && r["is_error"] != true,
                    "Grok: {}",
                    r["result"].as_str().unwrap_or("no successful result")
                );
                get(r, "result")?.to_owned()
            }
        };
        ensure!(!text.trim().is_empty(), "CLI returned no final answer");
        Ok(text.trim().into())
    }
}
async fn execute(
    p: &mut Progress,
    b: &Bot,
    dir: &Path,
    task: &str,
    context: &str,
) -> Result<String> {
    ensure!(
        env::var_os("RIGHTY_CHILD").is_none(),
        "nested Righty calls disabled"
    );
    ensure!(!task.trim().is_empty(), "empty task");
    let mut prompt = format!("{}\n\nTask:\n{task}", b.instructions);
    if !context.is_empty() {
        prompt += &format!("\n\nContext from the current conversation:\n{context}")
    }
    let temp = tempfile::tempdir()?;
    let (mut cmd, input) = command(
        b,
        dir,
        temp.path(),
        &prompt,
        &p.path.with_file_name("agy.log"),
    )?;
    let mut child = cmd
        .spawn()
        .with_context(|| format!("cannot start {}", b.provider))?;
    let _group = Group(child.id().context("child PID")? as i32);
    let mut stdin = child.stdin.take().unwrap();
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let send = async move {
        let _ = stdin.write_all(&input).await;
        drop(stdin);
    };
    tokio::pin!(send);
    let (mut sent, mut stdout_done, mut stderr_done) = (false, false, false);
    let mut status = None;
    let (mut buf, mut ebuf) = (vec![0; 65536], vec![0; 16384]);
    let (mut pending, mut stderr) = (Vec::new(), Vec::new());
    let mut output = Output::default();
    let deadline = p.start + Duration::from_secs(b.timeout);
    loop {
        let idle = p.last + Duration::from_secs(b.idle_timeout);
        tokio::select! {
         biased;
         _=tokio::time::sleep_until(deadline.min(idle))=>{
            let kind=if deadline<=idle{"total"}else{"idle"};
            p.info["timeout_kind"]=json!(kind);p.info["error_kind"]=json!("timeout");bail!("{} {kind} timeout",b.provider)
         }
         _=&mut send,if !sent=>sent=true,
         s=child.wait(),if status.is_none()=>{status=Some(s?);},
         n=out.read(&mut buf),if !stdout_done=>{
          let n=n?;
          if n==0{stdout_done=true;output.consume(p,&pending,&b.provider)}
          else{
           p.last=Instant::now();p.info["last_activity_at"]=json!(now());
           p.info["stdout_bytes"]=json!(p.info["stdout_bytes"].as_u64().unwrap_or(0)+n as u64);
           for chunk in buf[..n].split_inclusive(|v|*v==b'\n'){
             pending.extend_from_slice(chunk);
             ensure!(pending.len()<=LIMIT,"CLI event exceeds 16 MiB");
             if b.provider!="grok"&&chunk.ends_with(b"\n"){output.consume(p,&pending,&b.provider);pending.clear();}
           }
           if p.info["stdout_bytes"]==n || p.saved.elapsed()>=Duration::from_secs(1){p.store()?}
          }
         }
         n=err.read(&mut ebuf),if !stderr_done=>{
            let n=n?; stderr_done=n==0;stderr.extend_from_slice(&ebuf[..n]);
            if stderr.len()>65536{stderr.drain(..stderr.len()-65536);}
         }
        }
        if stdout_done
            && stderr_done
            && let Some(s) = status
        {
            return output.answer(p, b, temp.path(), s.success(), &stderr);
        }
    }
}
pub async fn run(key: &str, b: &Bot, dir: &Path, task: &str, context: &str, id: Uuid) -> V {
    let mut result = json!({
        "run_id":id.to_string(),
        "bot":key,
        "provider":b.provider,
        "requested_model":(!b.model.is_empty()).then_some(&b.model),
        "requested_effort":(!b.effort.is_empty()).then_some(&b.effort),
        "status":"running",
        "cwd":dir,
        "pid":std::process::id(),
        "started_at":now(),
        "timeout":b.timeout,
        "idle_timeout":b.idle_timeout,
        "stdout_bytes":0,
        "events":0
    });
    let Ok(root) = state() else {
        return merge(
            result,
            json!({"status":"error","error":"no state directory"}),
        );
    };
    let path = root
        .join("workers")
        .join(id.to_string())
        .join("status.json");
    result["progress_path"] = json!(path);
    if b.provider == "agy" {
        result["log_path"] = json!(path.with_file_name("agy.log"))
    }
    let start = Instant::now();
    let mut p = Progress {
        path,
        info: result,
        start,
        last: start,
        saved: start,
    };
    let answer = match p.store() {
        Ok(()) => execute(&mut p, b, dir, task, context).await,
        Err(e) => Err(e),
    };
    let (field, val) = match answer {
        Ok(s) => {
            p.info["status"] = json!("completed");
            ("text", s)
        }
        Err(e) => {
            p.info["status"] = json!("error");
            ("error", format!("{e:#}"))
        }
    };
    p.info["finished_at"] = json!(now());
    let _ = p.store();
    let mut result = p.info.clone();
    result[field] = json!(val);
    result
}
pub fn status(id: Option<&str>) -> Result<V> {
    fn record(path: &Path) -> Result<V> {
        let mut v = read(path)?;
        if v["status"] == "running" {
            for (k, f) in [
                ("started_at", "elapsed_seconds"),
                ("last_activity_at", "idle_seconds"),
            ] {
                if let Some(t) = v[k].as_str().or(v["started_at"].as_str())
                    && let Ok(t) = chrono::DateTime::parse_from_rfc3339(t)
                {
                    v[f] =
                        json!((chrono::Utc::now() - t.to_utc()).num_milliseconds() as f64 / 1000.);
                }
            }
        }
        Ok(v)
    }
    let base = state()?.join("workers");
    if let Some(id) = id {
        return record(&base.join(uuid(id)?).join("status.json"));
    }
    let mut paths = recent_files(&base, "status.json")?;
    Ok(V::Array(
        paths
            .drain(..)
            .take(20)
            .filter_map(|p| record(&p).ok())
            .collect(),
    ))
}
pub fn recent_files(base: &Path, name: &str) -> Result<Vec<PathBuf>> {
    if !base.exists() {
        return Ok(vec![]);
    }
    let mut paths: Vec<_> = fs::read_dir(base)?
        .flatten()
        .map(|e| e.path().join(name))
        .filter(|p| p.is_file())
        .collect();
    paths.sort_by_cached_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    Ok(paths)
}
