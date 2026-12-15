use crate::*;
use std::collections::{BTreeMap, HashSet};

fn path(id: &str) -> Result<PathBuf> {
    let root = state()?;
    for dir in ["runs", "articles"] {
        let p = root.join(dir).join(uuid(id)?).join("state.json");
        if p.is_file() {
            return Ok(p);
        }
    }
    bail!("unknown run")
}
pub fn load(cfg: &Path, key: &str, id: &str) -> Result<V> {
    let mut v = read(&path(id)?)?;
    ensure!(
        v["squad"] == key && v["config"] == json!(cfg) && v["attempts"].is_array(),
        "different squad or configuration"
    );
    // Rebuild host command paths when resuming a pre-migration or upgraded plugin.
    if v["status"] == "awaiting_host" {
        let a = last(&v);
        let reference = json!({"squad":key,"run_id":id,"revision":rev(&v)});
        let dir = Path::new(get(&v, "project")?);
        let h = if a["batch_size"].is_number() {
            server::handoff(cfg, dir, "run-parallel", key, reference)?
        } else {
            server::handoff(
                cfg,
                dir,
                "run-write",
                get(a, "bot")?,
                json!({"task":a["task"],"context":brief(&v,a),"assignment":reference}),
            )?
        };
        v["attempts"]
            .as_array_mut()
            .unwrap()
            .last_mut()
            .context("missing attempt")?["handoff"] = h;
    }
    Ok(v)
}
fn attempts(s: &V) -> &[V] {
    s["attempts"].as_array().expect("validated checkpoint")
}
fn rev(s: &V) -> usize {
    attempts(s).len() + s["delivery_changes"].as_u64().unwrap_or(0) as usize
}
fn last(s: &V) -> &V {
    attempts(s).last().unwrap_or(&V::Null)
}
fn group_start(s: &V) -> usize {
    attempts(s)
        .len()
        .saturating_sub(last(s)["batch_size"].as_u64().unwrap_or(1) as usize)
}
fn left(s: &V, q: &Squad) -> usize {
    let start = s["round_start"].as_u64().unwrap_or(0) as usize;
    q.max_handoffs.saturating_sub(
        attempts(s)
            .iter()
            .skip(start)
            .filter(|a| a["status"] == "completed")
            .count(),
    )
}
fn resolved(a: &V) -> bool {
    a["status"] == "completed" || a["status"] == "leader_fallback"
}
fn failures(s: &V) -> Vec<V> {
    let all = attempts(s);
    let parallel = s["parallel_start"].as_u64();
    let mut groups = BTreeMap::<&str, Vec<&V>>::new();
    for a in all.iter().skip(parallel.unwrap_or(0) as usize) {
        let key = if parallel.is_some() {
            a["bot"].as_str().unwrap_or("")
        } else {
            ""
        };
        groups.entry(key).or_default().push(a)
    }
    let mut result = vec![];
    for entries in groups.values() {
        let a = entries.last().unwrap();
        if resolved(a) {
            continue;
        }
        let mut ids = HashSet::new();
        for x in entries.iter().rev() {
            if x["bot"] != a["bot"] || x["task"] != a["task"] || x["status"] != "error" {
                break;
            }
            let Some(id) = x["worker_run_id"].as_str() else {
                break;
            };
            if !ids.insert(id) {
                break;
            }
        }
        result.push(json!({"member":a["bot"],"task":a["task"],"status":a["status"],"error":a["error"],"consecutive_failures":ids.len(),"fallback_allowed":ids.len()>=2}));
    }
    result
}
fn settle(s: &mut V) {
    let start = group_start(s);
    for a in s["attempts"].as_array_mut().unwrap().iter_mut().skip(start) {
        if a["status"] == "running" {
            a["status"] = json!("interrupted");
            a["error"] = json!("worker interrupted");
        }
    }
    if failures(s).is_empty() {
        s.as_object_mut().unwrap().remove("parallel_start");
        s.as_object_mut().unwrap().remove("error");
        s["status"] = json!(if s["feedback"].is_string() {
            "revising"
        } else {
            "ready"
        });
    } else {
        s["status"] = json!("blocked")
    }
}
fn snapshot(s: &V, q: &Squad, details: bool) -> V {
    let a = attempts(s);
    let count = |st: &str| a.iter().filter(|x| x["status"] == st).count();
    let mut result = json!({
        "run_id":s["run_id"],
        "revision":rev(s),
        "status":s["status"],
        "completed_handoffs":count("completed"),
        "failed_attempts":count("error")+count("interrupted"),
        "leader_fallbacks":count("leader_fallback"),
        "remaining_handoffs":left(s,q),
        "consecutive_failures":0,
        "fallback_allowed":false
    });
    if s["status"] == "blocked" {
        let errors = failures(s);
        if let Some(f) = errors
            .iter()
            .max_by_key(|v| v["consecutive_failures"].as_u64())
        {
            result["error"] = f["error"].clone();
            if f["consecutive_failures"] != 0 {
                result["consecutive_failures"] = f["consecutive_failures"].clone();
                result["fallback_allowed"] = f["fallback_allowed"].clone();
                result["failed_assignment"] = json!({"member":f["member"],"task":f["task"]})
            }
        }
        if s.get("parallel_start").is_some() {
            result["failed_assignments"] = json!(errors)
        }
        if s["error"] == "Handoff budget exhausted" && left(s, q) > 0 {
            result["status"] = json!("ready")
        }
    }
    if last(s)["batch_size"].is_number() {
        result["batch"]=V::Array(a[group_start(s)..].iter().map(|b|json!({"member":b["bot"],"status":b["status"],"worker_run_id":b["worker_run_id"]})).collect());
    }
    if let Some(v) = s["versions"].as_array().and_then(|a| a.last()) {
        result["latest"] = v.clone()
    }
    for k in ["feedback", "result"] {
        if let Some(v) = s.get(k) {
            result[k] = v.clone()
        }
    }
    if details {
        for k in [
            "task",
            "context",
            "attempts",
            "versions",
            "outputs",
            "superseded",
            "preview_url",
        ] {
            if let Some(v) = s.get(k) {
                result[k] = v.clone()
            }
        }
        if let Some(v) = s.get("stage") {
            result["legacy_stage"] = v.clone()
        }
    }
    result
}
fn brief(s: &V, a: &V) -> String {
    let mut b =
        json!({"original_task":s["task"],"original_context":s["context"],"handoff":a["context"]});
    if s["feedback"].is_string() {
        b["feedback"] = s["feedback"].clone();
        b["previous_files"] = s["versions"]
            .as_array()
            .and_then(|a| a.last())
            .map(|v| v["files"].clone())
            .unwrap_or_default()
    }
    b.to_string()
}
fn pending(s: &V, q: &Squad) -> V {
    let group = &attempts(s)[group_start(s)..];
    let mut reply = merge(
        last(s)["handoff"].clone(),
        json!({"squad_run_id":s["run_id"],"revision":rev(s),"remaining_handoffs":left(s,q)}),
    );
    if group.len() == 1 {
        reply["bot"] = last(s)["bot"].clone()
    } else {
        reply["members"] = V::Array(group.iter().map(|a| a["bot"].clone()).collect())
    }
    reply
}
fn dispatch(
    cfg: &Path,
    dir: &Path,
    s: &mut V,
    reg: &Registry,
    q: &Squad,
    action: &str,
    args: &V,
) -> Result<Option<V>> {
    let revision = number(args, "revision")?;
    let parallel = action == "assign_parallel";
    let jobs = if parallel {
        let a = args["assignments"]
            .as_array()
            .context("missing assignments")?;
        ensure!(a.len() >= 2, "choose two or more members");
        a.as_slice()
    } else {
        std::slice::from_ref(args)
    };
    let mut seen = HashSet::new();
    let mut group = vec![];
    for job in jobs {
        let member = get(job, "member")?;
        let task = get(job, "task")?;
        ensure!(
            q.members.iter().any(|m| m == member) && !task.trim().is_empty() && seen.insert(member),
            "choose distinct roster members with concrete tasks"
        );
        if let Some(roster) = s["members"].as_array() {
            ensure!(roster.iter().any(|m| m == member), "not an original member")
        }
        ensure!(
            job.get("context").is_none_or(V::is_string),
            "context must be text"
        );
        let mut row = json!({"bot":member,"task":task,"context":job["context"].as_str().unwrap_or(""),"started_at":now()});
        if parallel {
            ensure!(
                job.as_object().is_some_and(|j| j
                    .keys()
                    .all(|k| matches!(k.as_str(), "task" | "member" | "context"))),
                "unexpected assignment field"
            );
            row["batch_size"] = json!(jobs.len())
        }
        group.push(row);
    }
    if revision < rev(s) {
        let old = &attempts(s)[group_start(s)..];
        let mut result = snapshot(s, q, false);
        if !old.is_empty()
            && revision + old.len() == rev(s)
            && (parallel || old.len() > 1 || s["status"] == "awaiting_host")
        {
            ensure!(
                old.len() == group.len()
                    && old
                        .iter()
                        .zip(&group)
                        .all(|(a, b)| ["bot", "task", "context"].iter().all(|k| a[*k] == b[*k])),
                "request differs from saved assignment"
            );
            if s["status"] == "awaiting_host" {
                return Ok(Some(pending(s, q)));
            }
            result["results"] = json!(old)
        }
        return Ok(Some(result));
    }
    ensure!(
        revision == rev(s)
            && !matches!(
                s["status"].as_str(),
                Some("awaiting_host" | "completed" | "running")
            )
            && jobs.len() <= left(s, q),
        "invalid revision, closed run or insufficient budget"
    );
    ensure!(
        s["versions"].as_array().is_none_or(Vec::is_empty) || s["feedback"].is_string(),
        "open a revision before assigning work"
    );
    if s["parallel_start"].is_number() {
        let failed = failures(s);
        ensure!(
            group.iter().all(|a| failed
                .iter()
                .any(|f| f["member"] == a["bot"] && f["task"] == a["task"])),
            "retry unresolved assignments only"
        )
    }
    let needs_host = seen
        .iter()
        .any(|key| reg.bots[*key].sandbox.as_deref() != Some("read-only"));
    s["attempts"].as_array_mut().unwrap().extend(group);
    s.as_object_mut().unwrap().remove("error");
    if !needs_host {
        return Ok(None);
    }
    let reference = json!({"squad":s["squad"],"run_id":s["run_id"],"revision":rev(s)});
    let reply = if parallel {
        server::handoff(cfg, dir, "run-parallel", get(s, "squad")?, reference)?
    } else {
        let a = last(s);
        server::handoff(
            cfg,
            dir,
            "run-write",
            get(a, "bot")?,
            json!({"assignment":reference,"task":a["task"],"context":brief(s,a)}),
        )?
    };
    let start = group_start(s);
    let a = s["attempts"].as_array_mut().unwrap();
    for e in &mut a[start..] {
        e["status"] = json!("awaiting_host")
    }
    a.last_mut().unwrap()["handoff"] = reply;
    s["status"] = json!("awaiting_host");
    Ok(Some(pending(s, q)))
}

// One exclusive owner writes checkpoints. Drop aborts outstanding child tasks.
async fn execute(path: &Path, dir: &Path, s: &mut V, reg: &Registry, q: &Squad) -> Result<V> {
    let start = group_start(s);
    let n = attempts(s).len() - start;
    ensure!(n > 0 && left(s, q) >= n, "no capacity");
    if n > 1 && s.get("parallel_start").is_none() {
        s["parallel_start"] = json!(start)
    }
    let mut jobs = vec![];
    for i in start..start + n {
        let a = &mut s["attempts"][i];
        let key = get(a, "bot")?.to_owned();
        ensure!(q.members.contains(&key), "member removed");
        let bot = q.member(&key, reg.bot(&key)?);
        let id = Uuid::new_v4();
        a.as_object_mut().unwrap().remove("handoff");
        a["worker_run_id"] = json!(id.to_string());
        a["status"] = json!("running");
        let t = format!(
            "{}\n\n{}",
            include_str!("../assets/member.md"),
            get(a, "task")?
        );
        jobs.push((i, key, bot, t, brief(s, &s["attempts"][i]), id));
    }
    s["status"] = json!("running");
    save(path, s)?;
    let mut pool = tokio::task::JoinSet::new();
    for (i, key, bot, task, context, id) in jobs {
        let cwd = dir.to_path_buf();
        pool.spawn(async move { (i, runner::run(&key, &bot, &cwd, &task, &context, id).await) });
    }
    let mut reply = V::Null;
    while let Some(done) = pool.join_next().await {
        if let Ok((i, result)) = done {
            let a = &mut s["attempts"][i];
            for k in [
                "status",
                "text",
                "error",
                "error_kind",
                "timeout_kind",
                "progress_path",
                "log_path",
                "conversation_id",
                "last_activity_at",
                "elapsed_seconds",
                "idle_seconds",
            ] {
                if let Some(v) = result.get(k) {
                    a[k] = v.clone()
                }
            }
            reply = result;
            if n > 1 {
                save(path, s)?
            }
        }
    }
    settle(s);
    save(path, s)?;
    let mut snap = snapshot(s, q, false);
    if n > 1 {
        snap["results"] = json!(&attempts(s)[start..]);
        return Ok(snap);
    }
    if reply.is_null() {
        reply = json!({"status":"interrupted"})
    }
    for k in [
        "revision",
        "remaining_handoffs",
        "consecutive_failures",
        "fallback_allowed",
        "failed_assignment",
        "failed_assignments",
    ] {
        if let Some(v) = snap.get(k) {
            reply[k] = v.clone()
        }
    }
    Ok(merge(
        reply,
        json!({"squad":s["squad"],"squad_run_id":s["run_id"],"squad_status":s["status"]}),
    ))
}

pub async fn host(
    cfg: &Path,
    reg: &Registry,
    dir: &Path,
    reference: &V,
    member: Option<&str>,
) -> Result<V> {
    let key = get(reference, "squad")?;
    let q = reg.squad(key)?;
    let id = get(reference, "run_id")?;
    let file = path(id)?;
    let guard = lockfile(&file.with_file_name("lock"))?;
    guard.try_lock()?;
    let mut s = load(cfg, key, id)?;
    ensure!(
        s["project"] == json!(dir)
            && s["status"] == "awaiting_host"
            && number(reference, "revision")? == rev(&s),
        "stale host assignment"
    );
    let a = last(&s);
    ensure!(
        a["status"] == "awaiting_host"
            && match member {
                Some(m) => a["batch_size"].is_null() && a["bot"] == m,
                None => a["batch_size"].is_number(),
            },
        "wrong host assignment"
    );
    execute(&file, dir, &mut s, reg, q).await
}

pub async fn action(
    cfg: &Path,
    key: &str,
    reg: &Registry,
    q: &Squad,
    dir: &Path,
    action: &str,
    args: &V,
) -> Result<V> {
    ensure!(
        env::var_os("RIGHTY_CHILD").is_none(),
        "nested squad disabled"
    );
    if action == "run" {
        ensure!(!get(args, "task")?.trim().is_empty(), "empty task");
        let id = Uuid::new_v4().to_string();
        let s = json!({
            "run_id":id,
            "project":dir,
            "config":cfg,
            "squad":key,
            "members":q.members,
            "status":"host_leads",
            "created_at":now(),
            "task":args["task"],
            "context":args["context"].as_str().unwrap_or(""),
            "attempts":[],
            "review_required":!q.channels.is_empty()||!q.draft_only.is_empty()
        });
        save(&state()?.join("runs").join(&id).join("state.json"), &s)?;
        return Ok(snapshot(&s, q, false));
    }
    if action == "recent" {
        let query = args["query"].as_str().unwrap_or("").to_lowercase();
        let mut matches = vec![];
        for path in runner::recent_files(&state()?.join("runs"), "state.json")? {
            let Ok(s) = read(&path) else { continue };
            if s["project"] != json!(dir) || s["squad"] != key || s["config"] != json!(cfg) {
                continue;
            }
            let v = s["versions"]
                .as_array()
                .and_then(|a| a.last())
                .unwrap_or(&V::Null);
            let title = v["title"].as_str().or(s["task"].as_str()).unwrap_or("");
            if title.to_lowercase().contains(&query) {
                matches.push(json!({"run_id":s["run_id"],"title":title,"version":v["version"],"status":s["status"],"revision":rev(&s)}));
            }
            if matches.len() >= 20 {
                break;
            }
        }
        return Ok(json!({"runs":matches}));
    }
    let id = get(args, "run_id")?;
    let file = path(id)?;
    let guard = lockfile(&file.with_file_name("lock"))?;
    let locked = guard.try_lock().is_ok();
    let mut s = load(cfg, key, id)?;
    ensure!(s["project"] == json!(dir), "wrong project");
    if locked && s["status"] == "running" {
        settle(&mut s);
        save(&file, &s)?
    }
    if locked && delivery::revoke(&mut s, q) {
        s["delivery_changes"] = json!(s["delivery_changes"].as_u64().unwrap_or(0) + 1);
        save(&file, &s)?
    }
    if action == "status" {
        return Ok(snapshot(&s, q, args["details"] == true));
    }
    let revision = number(args, "revision")?;
    if matches!(action, "assign" | "assign_parallel") {
        ensure!(locked || revision < rev(&s), "assignment running");
        let old = rev(&s);
        if let Some(reply) = dispatch(cfg, dir, &mut s, reg, q, action, args)? {
            if old != rev(&s) {
                save(&file, &s)?
            }
            return Ok(reply);
        }
        return execute(&file, dir, &mut s, reg, q).await;
    }
    ensure!(locked, "assignment running");
    if action == "record_fallback"
        && revision.checked_add(1) == Some(rev(&s))
        && last(&s)["status"] == "leader_fallback"
        && last(&s)["bot"] == args["member"]
        && last(&s)["text"] == args["result"]
    {
        return Ok(snapshot(&s, q, false));
    }
    ensure!(revision == rev(&s), "stale revision, check run status");
    let mut extra = json!({});
    match action {
        "finish" => {
            let result = get(args, "result")?;
            ensure!(
                s["review_required"] != true
                    && !s["versions"].is_array()
                    && s["parallel_start"].is_null()
                    && resolved(last(&s))
                    && !result.trim().is_empty(),
                "incomplete or requires review"
            );
            ensure!(
                s["status"] != "completed" || s["result"] == result,
                "different final result"
            );
            s["status"] = json!("completed");
            s["result"] = json!(result)
        }
        "cancel_pending" => {
            let reason = get(args, "reason")?;
            if s["status"] != "awaiting_host" && last(&s)["cancel_reason"] == reason {
                return Ok(snapshot(&s, q, false));
            }
            ensure!(
                s["status"] == "awaiting_host" && !reason.trim().is_empty(),
                "no pending assignment or reason"
            );
            let start = group_start(&s);
            for a in s["attempts"].as_array_mut().unwrap().iter_mut().skip(start) {
                a.as_object_mut().unwrap().remove("handoff");
                a["status"] = json!("interrupted");
                a["error"] = json!(reason);
                a["cancel_reason"] = json!(reason)
            }
            s["status"] = json!("blocked");
        }
        "record_fallback" => {
            ensure!(
                s["status"] == "blocked" && !get(args, "result")?.trim().is_empty(),
                "no fallback available"
            );
            let f = failures(&s)
                .into_iter()
                .find(|f| f["member"] == args["member"] && f["fallback_allowed"] == true)
                .context("two distinct consecutive worker errors required")?;
            s["attempts"].as_array_mut().unwrap().push(json!({
                "status":"leader_fallback",
                "actor":"leader",
                "bot":f["member"],
                "task":f["task"],
                "text":args["result"],
                "recorded_at":now()
            }));
            settle(&mut s)
        }
        _ => {
            ensure!(
                !matches!(s["status"].as_str(), Some("completed" | "awaiting_host")),
                "closed or pending"
            );
            extra = delivery::change(&mut s, file.parent().unwrap(), dir, q, action, args)?;
            if action == "check_draft" {
                return Ok(merge(extra, json!({"revision":rev(&s)})));
            }
            s["delivery_changes"] = json!(s["delivery_changes"].as_u64().unwrap_or(0) + 1);
        }
    }
    save(&file, &s)?;
    Ok(merge(snapshot(&s, q, false), extra))
}
