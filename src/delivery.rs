use crate::*;
use std::os::unix::fs::PermissionsExt;

fn bytes(file: &Path, root: &Path) -> Result<Vec<u8>> {
    let p = file.canonicalize()?;
    ensure!(
        p.starts_with(root.canonicalize()?) && p.is_file(),
        "file outside project or not a regular file"
    );
    let b = fs::read(p)?;
    ensure!(!b.iter().all(u8::is_ascii_whitespace), "empty deliverable");
    Ok(b)
}
fn verify(item: &V, folder: &Path, project: &Path, q: &Squad, channels: &[&str]) -> Result<()> {
    let mut paths = vec![];
    for f in item["files"].as_array().context("missing files")? {
        for (k, root) in [("path", project), ("snapshot", folder)] {
            let p = Path::new(get(f, k)?);
            ensure!(
                digest(bytes(p, root)?) == f["sha256"],
                "reviewed files changed"
            );
            if k == "path" {
                paths.push(p.canonicalize()?);
            }
        }
    }
    for channel in channels {
        if let Some(patterns) = q
            .draft_only
            .get(*channel)
            .or_else(|| q.required_files.get(*channel))
        {
            for p in patterns {
                let pattern = glob::Pattern::new(p)?;
                let n = Path::new(p).components().count();
                let mut found = false;
                for path in &paths {
                    let rel = path.strip_prefix(project)?;
                    let count = rel.components().count();
                    if count >= n
                        && pattern.matches_path_with(
                            &rel.components().skip(count - n).collect::<PathBuf>(),
                            glob::MatchOptions {
                                require_literal_separator: true,
                                ..Default::default()
                            },
                        )
                    {
                        found = true;
                        break;
                    }
                }
                ensure!(found, "{channel}: missing reviewed file matching {p}");
            }
        }
    }
    Ok(())
}
fn refresh(s: &mut V, i: usize) {
    let v = &s["versions"][i];
    let states: Vec<_> = v["publications"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(|p| p["status"].as_str())
        .filter(|x| *x != "revoked")
        .collect();
    s["status"] = json!(
        if states.contains(&"publishing") || states.contains(&"unknown") {
            "publishing"
        } else if !states.contains(&"published") {
            "approved"
        } else if states.iter().all(|x| *x == "published") {
            "published"
        } else {
            "partially_published"
        }
    );
}
pub fn revoke(s: &mut V, q: &Squad) -> bool {
    let Some(i) = s["versions"]
        .as_array()
        .and_then(|a| a.len().checked_sub(1))
    else {
        return false;
    };
    let mut changed = false;
    for key in q.draft_only.keys() {
        let p = &s["versions"][i]["publications"][key];
        if matches!(
            p["status"].as_str(),
            Some("pending" | "failed" | "publishing" | "unknown")
        ) {
            s["versions"][i]["publications"][key] = merge(
                p.clone(),
                json!({"previous_status":p["status"],"status":"revoked","revoked_at":now(),"reason":"draft only"}),
            );
            changed = true
        }
    }
    if changed
        && matches!(
            s["status"].as_str(),
            Some("approved" | "publishing" | "partially_published")
        )
    {
        refresh(s, i)
    }
    changed
}
pub fn change(
    s: &mut V,
    folder: &Path,
    project: &Path,
    q: &Squad,
    action: &str,
    a: &V,
) -> Result<V> {
    let mut extra = json!({});
    let len = s["versions"].as_array().map_or(0, Vec::len);
    if action == "submit_review" {
        let title = get(a, "title")?;
        ensure!(
            matches!(s["status"].as_str(), Some("ready" | "revising"))
                && !title.trim().is_empty()
                && s["attempts"][0].is_object(),
            "complete work before review"
        );
        let mut files = vec![];
        let mut identity = vec![];
        for name in a["files"].as_array().context("missing files")? {
            let p = project.join(name.as_str().context("invalid filename")?);
            let content = bytes(&p, project)?;
            let sha = digest(&content);
            let snap = folder
                .join("artifacts")
                .join(&sha)
                .join(p.file_name().context("filename")?);
            if !snap.exists() {
                write(&snap, &content)?;
                fs::set_permissions(&snap, fs::Permissions::from_mode(0o400))?;
            }
            ensure!(
                !snap.is_symlink() && digest(bytes(&snap, folder)?) == sha,
                "snapshot changed"
            );
            identity.push(json!([p, sha]));
            files.push(json!({"path":p,"sha256":sha,"snapshot":snap}));
        }
        ensure!(!files.is_empty(), "no files");
        let sha = digest(json!([title, identity]).to_string());
        if len == 0 {
            s["versions"] = json!([])
        }
        s["versions"].as_array_mut().unwrap().push(json!({"version":len+1,"title":title,"files":files,"sha256":sha,"submitted_at":now(),"approvals":[],"publications":{}}));
        s["status"] = json!("awaiting_review");
        s.as_object_mut().unwrap().remove("feedback");
        return Ok(extra);
    }
    ensure!(
        len > 0 && s["feedback"].is_null() && number(a, "version")? == len,
        "use latest reviewed version"
    );
    let i = len - 1;
    let ch = a["channel"].as_str().unwrap_or("");
    let item = &s["versions"][i];
    match action {
        "revise" => {
            ensure!(
                s["status"] != "publishing" && !get(a, "feedback")?.trim().is_empty(),
                "provide feedback and reconcile pending publication"
            );
            s["versions"][i]["revision_request"] = json!({"feedback":a["feedback"],"at":now()});
            s["round_start"] = json!(s["attempts"].as_array().unwrap().len());
            s["status"] = json!("revising");
            s["feedback"] = a["feedback"].clone();
            return Ok(extra);
        }
        "check_draft" => {
            ensure!(q.draft_only.contains_key(ch), "not a draft-only channel");
            verify(item, folder, project, q, &[ch])?;
            return Ok(
                json!({"action":"save_draft_only","channel":ch,"version":len,"files":item["files"],"publish_allowed":false}),
            );
        }
        "approve" => {
            ensure!(
                s["status"] != "publishing"
                    && !get(a, "user_message")?.trim().is_empty()
                    && item["sha256"] == a["sha256"],
                "explicit approval and matching digest required"
            );
            let mut channels = vec![];
            for c in a["channels"].as_array().context("missing channels")? {
                let k = c.as_str().context("channel")?;
                ensure!(
                    q.channels.contains_key(k) && !channels.contains(&k),
                    "choose distinct authorized channels"
                );
                channels.push(k);
            }
            verify(item, folder, project, q, &channels)?;
            let item = &mut s["versions"][i];
            item["approvals"]
                .as_array_mut()
                .context("missing approvals")?
                .push(json!({"at":now(),"user_message":a["user_message"],"channels":channels}));
            for c in channels {
                let p = &mut item["publications"][c];
                if p.is_null() {
                    *p = json!({"status":"pending","attempts":[]})
                }
                if p["status"] != "published" {
                    p["target"] = json!(q.channels[c])
                }
            }
        }
        "begin_publish" => {
            let target = q.channels.get(ch).context("publication not allowed")?;
            let p = &item["publications"][ch];
            ensure!(
                item["approvals"][0].is_object()
                    && p["target"] == *target
                    && matches!(p["status"].as_str(), Some("pending" | "failed"))
                    && !item["publications"]
                        .as_object()
                        .unwrap()
                        .values()
                        .any(|p| p["status"] == "publishing"),
                "channel unavailable or already attempted"
            );
            verify(item, folder, project, q, &[ch])?;
            let prev = s["versions"].as_array().unwrap()[..i]
                .iter()
                .rev()
                .map(|v| &v["publications"][ch])
                .find(|p| p["status"] == "published")
                .map(|p| &p["url"]);
            let reservation = json!({"id":Uuid::new_v4().to_string(),"started_at":now(),"target":target,"previous_url":prev});
            extra["reservation"] = merge(
                reservation.clone(),
                json!({"action":if prev.is_some(){"update"}else{"publish"},"channel":ch}),
            );
            let p = &mut s["versions"][i]["publications"][ch];
            p["attempts"]
                .as_array_mut()
                .context("history")?
                .push(reservation);
            p["status"] = json!("publishing")
        }
        "record_publish" => {
            let target = q.channels.get(ch).context("publication not allowed")?;
            let outcome = get(a, "outcome")?;
            let evidence = get(a, "evidence")?;
            let p = &mut s["versions"][i]["publications"][ch];
            ensure!(
                p["target"] == *target
                    && matches!(p["status"].as_str(), Some("publishing" | "unknown"))
                    && matches!(outcome, "published" | "failed" | "unknown")
                    && !evidence.trim().is_empty(),
                "invalid publication outcome"
            );
            let entry = p["attempts"]
                .as_array_mut()
                .and_then(|v| v.last_mut())
                .context("missing reservation")?;
            ensure!(
                entry["id"] == get(a, "publication_id")? && entry["target"] == *target,
                "wrong reservation"
            );
            entry["outcome"] = json!(outcome);
            entry["evidence"] = json!(evidence);
            entry["checked_at"] = json!(now());
            if outcome == "published" {
                let url = url::Url::parse(evidence)?;
                let prefix = url::Url::parse(target)?;
                ensure!(
                    evidence.starts_with(target)
                        && url.origin() == prefix.origin()
                        && url.path().starts_with(prefix.path())
                        && url.path().trim_end_matches('/') != prefix.path().trim_end_matches('/')
                        && !evidence.contains(['\\', '\n', '\t', ' '])
                        && !evidence.contains("..")
                        && !evidence.to_lowercase().contains("%2e"),
                    "expected verified article URL"
                );
                p["url"] = json!(evidence)
            }
            p["status"] = json!(outcome);
        }
        _ => bail!("unknown action"),
    }
    refresh(s, i);
    Ok(extra)
}
