//! Data normalization models for Righty Mobile.

use crate::media::{attachment_label_re, is_image, item_sources, markdown_images, public_files};
use crate::{Error, Result};
use regex::Regex;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;

fn plugin_path_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^plugin://([^@/]+)@righty$").unwrap())
}

fn inline_righty_mention_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[@([^\]\r\n]+)\]\(plugin://([^@/\s)]+)@righty\)").unwrap())
}

pub(crate) fn inline_righty_bot_ids(text: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for cap in inline_righty_mention_re().captures_iter(text) {
        let id = cap[2].to_string();
        if seen.insert(id.clone()) {
            ids.push(id);
        }
    }
    ids
}

pub(crate) fn is_righty_mention_entry(entry: &Value) -> bool {
    entry.get("type").and_then(Value::as_str) == Some("mention")
        && plugin_path_re().is_match(s(entry.get("path")))
}

pub(crate) fn righty_mention_bot_id(entry: &Value) -> Option<String> {
    if entry.get("type").and_then(Value::as_str) != Some("mention") {
        return None;
    }
    plugin_path_re()
        .captures(s(entry.get("path")))
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

pub(crate) fn has_righty_mention(input: &Value) -> bool {
    input
        .as_array()
        .is_some_and(|arr| arr.iter().any(is_righty_mention_entry))
}

fn sanitize_mention_name(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !matches!(c, ']' | '\r' | '\n'))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn format_text_and_mentions(
    body: &str,
    bots: &[&Value],
) -> Result<(String, Vec<Value>)> {
    let mut seen_ids = HashSet::new();
    let inline_ids: HashSet<String> = inline_righty_bot_ids(body).into_iter().collect();
    let mut missing_prefixes: Vec<String> = Vec::new();
    let mut mentions: Vec<Value> = Vec::new();

    for bot in bots {
        let id = bot["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::invalid("无效的机器人配置。"))?;
        if !seen_ids.insert(id) {
            continue;
        }
        let raw_display = bot["displayName"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let display = sanitize_mention_name(raw_display, id);
        let uri = format!("plugin://{id}@righty");
        if !inline_ids.contains(id) {
            missing_prefixes.push(format!("[@{display}]({uri})"));
        }
        mentions.push(json!({"type": "mention", "name": display, "path": uri}));
    }

    let full_text = if missing_prefixes.is_empty() {
        body.to_string()
    } else {
        format!("{} {body}", missing_prefixes.join(" "))
    };
    Ok((full_text, mentions))
}

fn browser_activity_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"^ {0,3}::browser-complete\{title="((?:[^"\\\r\n]|\\.)*)"\}\s*$"#).unwrap()
    })
}

fn ansi_csi_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").unwrap())
}

fn control_chars_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]").unwrap())
}

fn reply_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?s)^\s*<send_user_message_question_reply>(.*)</send_user_message_question_reply>\s*$",
        )
        .unwrap()
    })
}

fn is_failed_status(s: &str) -> bool {
    matches!(
        s,
        "failed" | "error" | "interrupted" | "cancelled" | "timed_out"
    )
}

fn s(v: Option<&Value>) -> &str {
    v.and_then(Value::as_str).unwrap_or("")
}

fn value_to_str(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        other => other.to_string(),
    }
}

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() > limit {
        let mut out: String = text.chars().take(limit).collect();
        out.push('…');
        out
    } else {
        text.to_string()
    }
}

fn tail_chars(text: &str, limit: usize) -> &str {
    let count = text.chars().count();
    if count <= limit {
        return text;
    }
    let start = text
        .char_indices()
        .nth(count - limit)
        .map(|(i, _)| i)
        .unwrap_or(0);
    &text[start..]
}

fn stringify_preview(value: Option<&Value>, limit: usize) -> String {
    let Some(v) = value else {
        return String::new();
    };
    let text = match v {
        Value::Null => return String::new(),
        Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
    };
    truncate_chars(&text, limit)
}

fn command_preview(value: &str) -> String {
    let recent = tail_chars(value, 4096);
    let stripped = ansi_csi_re().replace_all(recent, "");
    let normalized = stripped.replace('\r', "\n");
    let cleaned = control_chars_re().replace_all(&normalized, "");
    tail_chars(&cleaned, 1200).to_string()
}

pub fn bot_ids(body: &Value) -> Result<Vec<&str>> {
    if body["botIds"].is_null() {
        return Ok(body["botId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .into_iter()
            .collect());
    }
    let ids = body["botIds"]
        .as_array()
        .ok_or_else(|| Error::invalid("无效的机器人列表"))?;
    let mut seen = HashSet::new();
    let mut out = vec![];
    for item in ids {
        let id = item
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::invalid("无效的机器人引用"))?;
        if seen.insert(id) {
            out.push(id)
        }
    }
    Ok(out)
}

pub fn input(text: &str, bots: &[&Value], files: &[PathBuf]) -> Result<Value> {
    let mut body = text.trim().to_string();
    let mut images: Vec<Value> = Vec::new();
    for path in files {
        if is_image(path) {
            images.push(json!({"type": "localImage", "path": path.to_string_lossy()}));
        } else {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("attachment");
            body.push_str(&format!("\n\n[附件：{name}](<{}>)", path.to_string_lossy()));
        }
    }
    let body = body.trim().to_string();
    let body = if body.is_empty() && !images.is_empty() {
        "请查看图片。".to_string()
    } else {
        body
    };
    if body.is_empty() {
        return Err(Error::new(400, "invalid_input", "消息内容不能为空。"));
    }
    let (full_text, mentions) = format_text_and_mentions(&body, bots)?;
    let mut out = Vec::with_capacity(1 + mentions.len() + images.len());
    out.push(json!({"type": "text", "text": full_text, "text_elements": []}));
    out.extend(mentions);
    out.extend(images);
    Ok(Value::Array(out))
}

fn normalize_user_input_list(items: Option<&Vec<Value>>) -> (String, Vec<Value>) {
    let mut texts: Vec<String> = Vec::new();
    let mut mentions: Vec<Value> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();

    if let Some(arr) = items {
        for entry in arr {
            let Some(obj) = entry.as_object() else {
                continue;
            };
            match s(obj.get("type")) {
                "text" => {
                    let txt = obj.get("text").map(value_to_str).unwrap_or_default();
                    if !txt.is_empty() {
                        texts.push(
                            attachment_label_re()
                                .replace_all(&txt, "📎 $1")
                                .into_owned(),
                        );
                    }
                }
                "mention" => {
                    let path = obj.get("path").map(value_to_str).unwrap_or_default();
                    let name = obj
                        .get("name")
                        .map(value_to_str)
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| path.clone());
                    if !path.is_empty() && seen_paths.insert(path.clone()) {
                        let bot_id = plugin_path_re()
                            .captures(&path)
                            .and_then(|c| c.get(1))
                            .map(|m| m.as_str().to_string());
                        let is_righty = bot_id.is_some();
                        mentions.push(json!({
                            "name": name,
                            "path": path,
                            "botId": bot_id,
                            "isRighty": is_righty,
                            "stage": "mentioned",
                            "label": format!("已发出引用 @{name}"),
                        }));
                    }
                }
                "image" => texts.push("[图片]".into()),
                "localImage" => texts.push("[本地图片]".into()),
                _ => {}
            }
        }
    }
    (texts.join("\n").trim().to_string(), mentions)
}

fn extract_mcp_json_payload(result: Option<&Value>) -> Option<Value> {
    let obj = result?.as_object()?;
    if let Some(sc) = obj.get("structuredContent").filter(|v| v.is_object()) {
        return Some(sc.clone());
    }
    if let Some(content) = obj.get("content").and_then(Value::as_array) {
        for block in content {
            if block.get("type").and_then(Value::as_str) == Some("text")
                && let Some(raw) = block.get("text").and_then(Value::as_str)
            {
                let trimmed = raw.trim();
                if trimmed.starts_with('{')
                    && trimmed.ends_with('}')
                    && let Ok(parsed @ Value::Object(_)) = serde_json::from_str::<Value>(trimmed)
                {
                    return Some(parsed);
                }
            }
        }
    }
    if obj.get("status").and_then(Value::as_str).is_some() {
        return Some(Value::Object(obj.clone()));
    }
    None
}

fn build_righty_status(item: &Value) -> Option<Value> {
    let server = s(item.get("server"));
    let bot_id = server.strip_prefix("righty-")?;
    let tool = s(item.get("tool"));
    let raw_status = s(item.get("status"));
    let error = item.get("error").filter(|v| !v.is_null());
    let result = item.get("result");
    let payload = extract_mcp_json_payload(result);
    let is_error_flag = result
        .and_then(|r| r.get("isError"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let payload_status = payload
        .as_ref()
        .and_then(|p| p.get("status"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let worker_run_id = payload
        .as_ref()
        .and_then(|p| {
            p.get("worker_run_id")
                .or_else(|| p.get("workerRunId"))
                .or_else(|| p.get("run_id"))
        })
        .cloned()
        .unwrap_or(Value::Null);

    if raw_status == "inProgress" {
        return Some(json!({
            "botId": bot_id,
            "tool": tool,
            "status": raw_status,
            "stage": "tool_running",
            "label": "已调用工具，执行中",
            "detail": Value::Null,
            "workerRunId": worker_run_id,
        }));
    }

    let truthy_error = error.is_some_and(|e| match e {
        Value::Bool(false) => false,
        Value::String(st) => !st.is_empty(),
        Value::Object(m) => !m.is_empty(),
        Value::Array(a) => !a.is_empty(),
        _ => true,
    });

    if truthy_error || is_error_flag || raw_status == "failed" || is_failed_status(&payload_status)
    {
        let detail = if let Some(err) = error.filter(|_| truthy_error) {
            if let Some(msg) = err.get("message").and_then(Value::as_str) {
                Value::String(msg.to_string())
            } else {
                Value::String(value_to_str(err))
            }
        } else if let Some(p) = payload.as_ref() {
            let d = p
                .get("error")
                .filter(|v| !v.is_null() && v.as_str() != Some(""))
                .or_else(|| {
                    p.get("message")
                        .filter(|v| !v.is_null() && v.as_str() != Some(""))
                })
                .or_else(|| {
                    p.get("summary")
                        .filter(|v| !v.is_null() && v.as_str() != Some(""))
                })
                .map(value_to_str)
                .unwrap_or_else(|| payload_status.clone());
            Value::String(d)
        } else {
            Value::Null
        };
        let status = if !raw_status.is_empty() {
            raw_status
        } else if !payload_status.is_empty() {
            &payload_status
        } else {
            "failed"
        };
        return Some(json!({
            "botId": bot_id,
            "tool": tool,
            "status": status,
            "stage": "bot_failed",
            "label": "机器人执行失败",
            "detail": detail,
            "workerRunId": worker_run_id,
        }));
    }

    if payload_status == "requires_host_execution" {
        return Some(json!({
            "botId": bot_id,
            "tool": tool,
            "status": payload_status,
            "stage": "tool_returned",
            "label": "工具已返回，等待宿主执行",
            "detail": Value::Null,
            "workerRunId": worker_run_id,
        }));
    }

    if raw_status == "completed" && payload_status != "completed" {
        let status = if payload_status.is_empty() {
            raw_status
        } else {
            &payload_status
        };
        return Some(json!({
            "botId": bot_id,
            "tool": tool,
            "status": status,
            "stage": "tool_returned",
            "label": "工具已返回，尚未确认机器人完成",
            "detail": Value::Null,
            "workerRunId": worker_run_id,
        }));
    }

    if raw_status == "completed" {
        return Some(json!({
            "botId": bot_id,
            "tool": tool,
            "status": raw_status,
            "stage": "bot_succeeded",
            "label": "机器人执行成功",
            "detail": Value::Null,
            "workerRunId": worker_run_id,
        }));
    }

    let status = if raw_status.is_empty() {
        "unknown"
    } else {
        raw_status
    };
    Some(json!({
        "botId": bot_id,
        "tool": tool,
        "status": status,
        "stage": "tool_called",
        "label": "已调用工具",
        "detail": Value::Null,
        "workerRunId": worker_run_id,
    }))
}

pub(crate) fn question_list(value: Option<&Value>, native: bool) -> Vec<Value> {
    let Some(arr) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    if arr.is_empty() || arr.len() > 32 {
        return Vec::new();
    }
    let mut result = Vec::with_capacity(arr.len());
    for q in arr {
        let Some(obj) = q.as_object() else {
            return Vec::new();
        };
        let title = obj
            .get(if native { "question" } else { "title" })
            .and_then(Value::as_str)
            .unwrap_or("");
        if title.trim().is_empty() {
            return Vec::new();
        }
        let options = match obj.get("options") {
            None | Some(Value::Null) => &[][..],
            Some(Value::Array(a)) => a.as_slice(),
            Some(_) => return Vec::new(),
        };
        let id_val = if native {
            match obj.get("id").and_then(Value::as_str) {
                Some(id) if !id.is_empty() => Value::String(id.to_string()),
                _ => return Vec::new(),
            }
        } else {
            Value::Null
        };
        let mut choices = Vec::with_capacity(options.len());
        for opt in options {
            let (label, desc) = if native && let Some(o) = opt.as_object() {
                (
                    o.get("label").and_then(Value::as_str).unwrap_or(""),
                    o.get("description").map(value_to_str).unwrap_or_default(),
                )
            } else if let Some(l) = opt.as_str() {
                (l, String::new())
            } else {
                return Vec::new();
            };
            if label.trim().is_empty() {
                return Vec::new();
            }
            choices.push(json!({"label": label, "description": desc}));
        }
        let is_other = !native
            || choices.is_empty()
            || obj.get("isOther").and_then(Value::as_bool).unwrap_or(false);
        let is_secret = native
            && obj
                .get("isSecret")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        result.push(json!({
            "title": title,
            "options": choices,
            "other": is_other,
            "secret": is_secret,
            "id": id_val,
        }));
    }
    result
}

pub(crate) fn reply_ids(text: &str) -> HashSet<String> {
    let mut ids = HashSet::new();
    let Some(cap) = reply_tag_re().captures(text) else {
        return ids;
    };
    let Ok(Value::Array(answers)) = serde_json::from_str::<Value>(cap.get(1).unwrap().as_str())
    else {
        return ids;
    };
    for ans in answers {
        let Some(qid_str) = ans.get("questionItemId").and_then(Value::as_str) else {
            return HashSet::new();
        };
        let Ok(Value::Array(key)) = serde_json::from_str::<Value>(qid_str) else {
            return HashSet::new();
        };
        if key.len() == 3
            && key[0].as_str() == Some("request_user_input_async")
            && let Some(call_id) = key[1].as_str()
        {
            ids.insert(call_id.to_string());
        }
    }
    ids
}

pub fn mark_answered(turns: &mut [Value]) {
    let mut asks: HashMap<String, (usize, usize)> = HashMap::new();
    let mut answered_keys: Vec<String> = Vec::new();

    for (ti, turn) in turns.iter().enumerate() {
        let Some(items) = turn.get("items").and_then(Value::as_array) else {
            continue;
        };
        for (ii, item) in items.iter().enumerate() {
            let has_questions = item
                .get("questions")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            if has_questions && let Some(id) = item.get("id").and_then(Value::as_str) {
                asks.insert(id.to_string(), (ti, ii));
            }
            if item.get("type").and_then(Value::as_str) == Some("userMessage") {
                let text = s(item.get("text"));
                for key in reply_ids(text) {
                    if asks.contains_key(&key) {
                        answered_keys.push(key);
                    }
                }
            }
        }
    }

    for key in answered_keys {
        if let Some(&(ti, ii)) = asks.get(&key)
            && let Some(item) = turns
                .get_mut(ti)
                .and_then(|t| t.get_mut("items"))
                .and_then(Value::as_array_mut)
                .and_then(|a| a.get_mut(ii))
                .and_then(Value::as_object_mut)
        {
            item.insert("answered".into(), Value::Bool(true));
        }
    }
}

pub fn item(raw: &Value) -> Value {
    let itype = raw
        .get("type")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .unwrap_or("unknown");
    let item_id = raw.get("id").map(value_to_str).unwrap_or_default();

    match itype {
        "userMessage" => {
            let (text, mentions) =
                normalize_user_input_list(raw.get("content").and_then(Value::as_array));
            json!({
                "id": item_id,
                "type": itype,
                "text": text,
                "mentions": mentions,
                "clientId": raw.get("clientId").cloned().unwrap_or(Value::Null),
                "imageCount": item_sources(raw).len(),
                "files": public_files(raw),
            })
        }
        "imageGeneration" | "imageView" => {
            let failed = raw.get("failure").is_some_and(|v| {
                !v.is_null() && v.as_bool() != Some(false) && v.as_str() != Some("")
            });
            json!({
                "type": itype,
                "id": item_id,
                "status": raw.get("status").cloned().unwrap_or(Value::Null),
                "imageCount": if failed { 0 } else { 1 },
            })
        }
        "agentMessage" => {
            let text = s(raw.get("text"));
            let phase = raw.get("phase").cloned().unwrap_or(Value::Null);
            let questions = question_list(raw.get("questions"), false);
            if !questions.is_empty() && !item_id.is_empty() {
                return json!({
                    "id": item_id,
                    "type": itype,
                    "phase": phase,
                    "text": text,
                    "questions": questions,
                    "markdownImages": [],
                });
            }
            if let Some(cap) = browser_activity_re().captures(text) {
                let title = cap.get(1).unwrap().as_str().replace("\\\"", "\"");
                let label = if title
                    .to_ascii_lowercase()
                    .contains("browser access unavailable")
                {
                    "浏览器不可用"
                } else {
                    "浏览器操作结束"
                };
                return json!({
                    "id": item_id,
                    "type": itype,
                    "phase": phase,
                    "text": label,
                    "browserActivity": title,
                    "markdownImages": [],
                });
            }
            json!({
                "id": item_id,
                "type": itype,
                "text": text,
                "phase": phase,
                "markdownImages": markdown_images(text),
                "files": public_files(raw),
            })
        }
        "mcpToolCall" => {
            let righty_status = build_righty_status(raw).unwrap_or(Value::Null);
            let mut preview = stringify_preview(raw.get("result"), 1000);
            let raw_err = raw.get("error").filter(|v| !v.is_null());
            let mut error = raw_err.and_then(|e| {
                let st = stringify_preview(Some(e), 600);
                if st.is_empty() { None } else { Some(st) }
            });
            let mut failure: Option<&str> = None;
            if s(raw.get("status")) == "failed" && s(raw.get("server")) == "cua_repl" {
                let combined = format!("{}{}", error.as_deref().unwrap_or(""), preview);
                if combined.contains("Sky Computer Use native pipe startup failed") {
                    failure = Some("电脑控制连接失败");
                    error = Some("Mac 未能启动电脑控制通道，浏览器或桌面操作未执行。".into());
                    preview.clear();
                } else if combined.contains("native pipe closed before response") {
                    failure = Some("桌面工具连接中断");
                    error = Some("Mac 的桌面工具连接已中断，请在桌面版核对操作结果。".into());
                    preview.clear();
                }
            }
            json!({
                "id": item_id,
                "type": itype,
                "server": s(raw.get("server")),
                "tool": s(raw.get("tool")),
                "status": s(raw.get("status")),
                "durationMs": raw.get("durationMs").cloned().unwrap_or(Value::Null),
                "argumentsPreview": stringify_preview(raw.get("arguments"), 400),
                "resultPreview": preview,
                "error": error,
                "failureLabel": failure,
                "rightyStatus": righty_status,
            })
        }
        "commandExecution" => json!({
            "id": item_id,
            "type": itype,
            "command": s(raw.get("command")),
            "cwd": s(raw.get("cwd")),
            "status": s(raw.get("status")),
            "exitCode": raw.get("exitCode").cloned().unwrap_or(Value::Null),
            "durationMs": raw.get("durationMs").cloned().unwrap_or(Value::Null),
            "outputPreview": command_preview(s(raw.get("aggregatedOutput"))),
        }),
        "fileChange" => {
            let changes = raw
                .get("changes")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let paths: Vec<String> = changes
                .iter()
                .take(20)
                .filter_map(|ch| {
                    let p = ch.get("path").and_then(Value::as_str).unwrap_or("");
                    if p.is_empty() {
                        None
                    } else {
                        Some(p.to_string())
                    }
                })
                .collect();
            let patches: Vec<Value> = changes
                .iter()
                .take(10)
                .filter_map(|ch| {
                    let diff = ch.get("diff")?;
                    let diff_preview = stringify_preview(Some(diff), 8000);
                    if diff_preview.is_empty() {
                        return None;
                    }
                    Some(json!({
                        "path": s(ch.get("path")),
                        "diff": diff_preview,
                    }))
                })
                .collect();
            json!({
                "id": item_id,
                "type": itype,
                "status": s(raw.get("status")),
                "paths": paths,
                "files": public_files(raw),
                "changeCount": changes.len(),
                "patches": patches,
            })
        }
        "reasoning" => {
            let text = match raw.get("summary") {
                Some(Value::Array(arr)) => arr
                    .iter()
                    .map(value_to_str)
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n"),
                Some(other) => value_to_str(other),
                None => String::new(),
            };
            json!({
                "id": item_id,
                "type": itype,
                "text": text.trim(),
            })
        }
        "plan" => json!({
            "id": item_id,
            "type": itype,
            "text": s(raw.get("text")),
        }),
        "webSearch" => json!({
            "id": item_id,
            "type": itype,
            "query": s(raw.get("query")),
        }),
        _ => json!({
            "id": item_id,
            "type": itype,
            "status": raw.get("status").cloned().unwrap_or(Value::Null),
        }),
    }
}

pub fn turn(raw: &Value) -> Value {
    let items: Vec<Value> = raw
        .get("items")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter(|i| i.is_object()).map(item).collect())
        .unwrap_or_default();
    json!({
        "id": s(raw.get("id")),
        "status": s(raw.get("status")),
        "items": items,
        "durationMs": raw.get("durationMs").cloned().unwrap_or(Value::Null),
        "error": raw.get("error").cloned().unwrap_or(Value::Null),
    })
}

pub(crate) struct QueueEditParts {
    pub prefix: String,
    pub edit_text: String,
    pub edit_mentions: Vec<Value>,
    pub suffix: String,
}

pub(crate) fn queue_edit_parts(inputs: &[Value]) -> Option<QueueEditParts> {
    let texts: Vec<&Value> = inputs
        .iter()
        .filter(|e| e.get("type").and_then(Value::as_str) == Some("text"))
        .collect();
    if texts.len() != 1 {
        return None;
    }
    let has_elems = |k: &str| {
        texts[0]
            .get(k)
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
    };
    if has_elems("text_elements") || has_elems("textElements") {
        return None;
    }
    let mut body = s(texts[0].get("text")).to_string();
    let mut prefix = String::new();
    for entry in inputs {
        if entry.get("type").and_then(Value::as_str) == Some("mention")
            && !is_righty_mention_entry(entry)
        {
            let marker = format!("[@{}]({})", s(entry.get("name")), s(entry.get("path")));
            if let Some(rest) = body.strip_prefix(&marker) {
                prefix.push_str(&format!("{marker} "));
                body = rest.trim_start().to_string();
            }
        }
    }
    let mut suffix = String::new();
    let re = attachment_label_re();
    while let Some(m) = re.find_iter(&body).find(|m| m.end() == body.len()) {
        suffix = format!("\n\n{}{suffix}", m.as_str());
        body = body[..m.start()].trim_end().to_string();
    }
    if re.is_match(&body) {
        return None;
    }

    let mut edit_text = String::new();
    let mut edit_mentions: Vec<Value> = Vec::new();
    let declared: HashSet<_> = inputs.iter().filter_map(righty_mention_bot_id).collect();
    let mut seen_inline_paths: HashSet<String> = HashSet::new();
    let mut cursor = 0usize;
    let mut utf16_pos = 0usize;

    for cap in inline_righty_mention_re().captures_iter(&body) {
        let full = cap.get(0).unwrap();
        let display = cap.get(1).unwrap().as_str();
        let bot_id = cap.get(2).unwrap().as_str();
        if !declared.contains(bot_id) {
            continue;
        }
        let before = &body[cursor..full.start()];
        edit_text.push_str(before);
        utf16_pos += before.encode_utf16().count();

        let token = format!("@{display}");
        let start = utf16_pos;
        let len = token.encode_utf16().count();
        edit_text.push_str(&token);
        utf16_pos += len;

        seen_inline_paths.insert(format!("plugin://{bot_id}@righty"));
        edit_mentions.push(json!({
            "id": bot_id,
            "token": token,
            "start": start,
        }));
        cursor = full.end();
    }
    edit_text.push_str(&body[cursor..]);

    // Defensive fallback for Righty mention entries without inline links in text.
    let mut prepend = String::new();
    let mut prepend_mentions: Vec<Value> = Vec::new();
    let mut prepend_utf16 = 0usize;
    let mut seen_prepend_paths: HashSet<String> = HashSet::new();
    for entry in inputs {
        if let Some(bot_id) = righty_mention_bot_id(entry) {
            let path = s(entry.get("path")).to_string();
            if seen_inline_paths.contains(&path) || !seen_prepend_paths.insert(path) {
                continue;
            }
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .unwrap_or(&bot_id);
            let token = format!("@{name}");
            let start = prepend_utf16;
            let len = token.encode_utf16().count();
            prepend.push_str(&token);
            prepend.push(' ');
            prepend_utf16 += len + 1;
            prepend_mentions.push(json!({
                "id": bot_id,
                "token": token,
                "start": start,
            }));
        }
    }
    if !prepend.is_empty() {
        for m in &mut edit_mentions {
            if let Some(obj) = m.as_object_mut()
                && let Some(start) = obj.get("start").and_then(Value::as_u64)
            {
                obj.insert("start".into(), json!(start as usize + prepend_utf16));
            }
        }
        prepend_mentions.extend(edit_mentions);
        edit_mentions = prepend_mentions;
        edit_text = format!("{prepend}{edit_text}");
    }

    Some(QueueEditParts {
        prefix,
        edit_text,
        edit_mentions,
        suffix,
    })
}

// Resolve only the Righty links that were part of the queued input.
pub fn edit_queue_input(input: &mut Vec<Value>, prefix: &str, text: &str, suffix: &str) {
    let original = input
        .iter()
        .find(|i| i["type"] == "text")
        .map(|i| s(i.get("text")).to_owned())
        .unwrap_or_default();
    let mut links = Vec::new();
    for v in input.iter().filter(|i| i["type"] == "mention") {
        let path = s(v.get("path"));
        let name = format!("@{}", s(v.get("name")));
        let link = format!("[{name}]({path})");
        if plugin_path_re().is_match(path) && original.contains(&link) {
            links.push((name, link, path.to_owned()));
        }
    }
    links.sort_by_key(|(token, _, _)| std::cmp::Reverse(token.len()));
    let mut used = HashSet::new();
    let mut body = String::from(prefix);
    let mut remaining = text;
    while let Some(at) = remaining.find('@') {
        let before = &remaining[..at];
        let prev_ok = before
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '_' | '+' | '-'));
        body.push_str(before);
        remaining = &remaining[at..];
        if prev_ok
            && let Some((token, marker, path)) = links.iter().find(|(token, _, _)| {
                remaining.starts_with(token)
                    && remaining[token.len()..]
                        .chars()
                        .next()
                        .is_none_or(|c| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
            })
        {
            body.push_str(marker);
            used.insert(path.as_str());
            remaining = &remaining[token.len()..];
        } else {
            body.push('@');
            remaining = &remaining[1..];
        }
    }
    body.push_str(remaining);
    body.push_str(suffix);
    input.retain_mut(|item| {
        if item["type"] == "text" {
            item["text"] = json!(body);
        }
        let path = s(item.get("path"));
        item["type"] != "mention" || used.contains(path) || !links.iter().any(|(_, _, p)| p == path)
    });
}

fn canonicalize_json(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let sorted: BTreeMap<String, Value> = m
                .iter()
                .map(|(k, val)| (k.clone(), canonicalize_json(val)))
                .collect();
            let mut out = Map::new();
            for (k, val) in sorted {
                out.insert(k, val);
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}

pub fn queued(raw: &Value) -> Value {
    let inputs = raw
        .get("input")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let (text, mentions) = normalize_user_input_list(Some(&inputs.to_vec()));
    let (edit_text, edit_mentions) = match queue_edit_parts(inputs) {
        Some(parts) => (Some(parts.edit_text), parts.edit_mentions),
        None => (None, Vec::new()),
    };
    let canonical = serde_json::to_string(&canonicalize_json(&Value::Array(inputs.to_vec())))
        .unwrap_or_else(|_| "[]".into());
    let revision = hex::encode(Sha256::digest(canonical.as_bytes()));
    json!({
        "id": s(raw.get("id")),
        "clientUserMessageId": s(raw.get("clientUserMessageId")),
        "text": text,
        "mentions": mentions,
        "editText": edit_text,
        "editMentions": edit_mentions,
        "revision": revision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn builds_user_input_with_images_files_and_bot() {
        let tmp = tempfile::tempdir().unwrap();
        let img = tmp.path().join("pic.png");
        fs::write(&img, b"\x89PNG\r\n\x1a\n1234").unwrap();
        let doc = tmp.path().join("notes.txt");
        fs::write(&doc, b"hello").unwrap();

        assert!(input("   ", &[], &[]).is_err());

        let only_img = input("", &[], std::slice::from_ref(&img)).unwrap();
        assert_eq!(only_img[0]["text"], "请查看图片。");
        assert_eq!(only_img[1]["type"], "localImage");

        let bot = json!({"id": "tasker", "displayName": "Tasker"});
        let with_bot = input("运行", &[&bot], &[doc]).unwrap();
        let arr = with_bot.as_array().unwrap();
        assert!(
            arr[0]["text"]
                .as_str()
                .unwrap()
                .starts_with("[@Tasker](plugin://tasker@righty) 运行")
        );
        assert!(
            arr[0]["text"]
                .as_str()
                .unwrap()
                .contains("[附件：notes.txt](<")
        );
        assert_eq!(arr[1]["type"], "mention");
        assert_eq!(arr[1]["path"], "plugin://tasker@righty");
    }

    #[test]
    fn normalizes_agent_messages_questions_and_browser_activity() {
        let q = item(&json!({
            "id": "ask-1",
            "type": "agentMessage",
            "text": "请选择",
            "questions": [{"title": "方向", "options": ["A", "B"]}],
        }));
        assert_eq!(q["questions"][0]["title"], "方向");
        assert_eq!(q["questions"][0]["options"][0]["label"], "A");

        let mut turns = vec![json!({
            "id": "t1",
            "items": [
                q,
                item(&json!({
                    "id": "u1",
                    "type": "userMessage",
                    "content": [{
                        "type": "text",
                        "text": r#"<send_user_message_question_reply>[{"questionItemId":"[\"request_user_input_async\",\"ask-1\",0]","answer":"A"}]</send_user_message_question_reply>"#,
                    }],
                })),
            ],
        })];
        mark_answered(&mut turns);
        assert_eq!(turns[0]["items"][0]["answered"], true);

        let br = item(&json!({
            "id": "b1",
            "type": "agentMessage",
            "text": r#"::browser-complete{title="Checked \"docs\""}"#,
        }));
        assert_eq!(br["text"], "浏览器操作结束");
        assert_eq!(br["browserActivity"], r#"Checked "docs""#);
    }

    #[test]
    fn normalizes_command_preview_and_mcp_status() {
        let long_out = format!("{}hello \x1b[32mworld\x1b[0m\r\n", "x".repeat(5000));
        let cmd = item(&json!({
            "id": "c1",
            "type": "commandExecution",
            "command": "echo",
            "status": "completed",
            "aggregatedOutput": long_out,
        }));
        let out = cmd["outputPreview"].as_str().unwrap();
        assert_eq!(out.chars().count(), 1200);
        assert!(!out.contains('\x1b'));
        assert!(out.ends_with("hello world\n\n"));

        let mcp = item(&json!({
            "id": "m1",
            "type": "mcpToolCall",
            "server": "righty-tasker",
            "tool": "run",
            "status": "completed",
            "result": {"structuredContent": {"status": "completed", "worker_run_id": "wr-1"}},
        }));
        assert_eq!(mcp["rightyStatus"]["stage"], "bot_succeeded");
        assert_eq!(mcp["rightyStatus"]["workerRunId"], "wr-1");

        let cua = item(&json!({
            "id": "m2",
            "type": "mcpToolCall",
            "server": "cua_repl",
            "tool": "act",
            "status": "failed",
            "error": "Sky Computer Use native pipe startup failed",
        }));
        assert_eq!(cua["failureLabel"], "电脑控制连接失败");
        assert_eq!(cua["resultPreview"], "");
    }

    #[test]
    fn accepts_legacy_or_multiple_unique_bot_ids_in_text_order() {
        assert_eq!(bot_ids(&json!({"botId":"tasker"})).unwrap(), ["tasker"]);
        assert_eq!(
            bot_ids(&json!({"botId":"coder","botIds":["coder","reviewer","coder"]})).unwrap(),
            ["coder", "reviewer"]
        );
        assert!(bot_ids(&json!({"botIds":["coder", 3]})).is_err());
        assert!(bot_ids(&json!({"botIds":"coder"})).is_err());
    }

    #[test]
    fn inline_bots_survive_queue_edits_with_files() {
        let coder = json!({"id":"coder","displayName":"Coder"});
        let reviewer = json!({"id":"reviewer","displayName":"Reviewer"});
        let text = "请 [@Coder](plugin://coder@righty) 写，再请 [@Reviewer](plugin://reviewer@righty) 审核。";
        let mut data = input(text, &[&coder, &reviewer], &[]).unwrap();
        let input = data.as_array_mut().unwrap();
        assert_eq!(input[0]["text"], text);
        assert_eq!(input[1]["path"], "plugin://coder@righty");
        assert_eq!(input[2]["path"], "plugin://reviewer@righty");
        let file =
            "[附件：doc.txt](</tmp/s/uploads/aa-bb/0123456789abcdef0123456789abcdef/doc.txt>)";
        input[0]["text"] = json!(format!("{text}\n\n{file}"));
        input.push(json!({"type":"localImage","path":"/tmp/pic.png"}));
        let parts = queue_edit_parts(input).unwrap();
        assert_eq!(parts.edit_text, "请 @Coder 写，再请 @Reviewer 审核。");
        assert_eq!(parts.edit_mentions.len(), 2);
        edit_queue_input(input, &parts.prefix, "请 @Reviewer 检查", &parts.suffix);
        assert_eq!(
            input[0]["text"],
            format!("请 [@Reviewer](plugin://reviewer@righty) 检查\n\n{file}")
        );
        assert_eq!(input[1]["path"], "plugin://reviewer@righty");
        assert_eq!(input[2]["type"], "localImage");
        assert_eq!(input.len(), 3);
    }

    #[test]
    fn builds_multi_bot_inline_and_mixed_mentions() {
        let helper = json!({"id": "helper", "displayName": "Helper Bot"});
        let tasker = json!({"id": "tasker", "displayName": "Tasker"});
        let reviewer = json!({"id": "reviewer", "displayName": "Reviewer"});
        let msg = "请 [@Tasker](plugin://tasker@righty) 调研，再让 [@Reviewer](plugin://reviewer@righty) 审核，最后由 [@Tasker](plugin://tasker@righty) 汇总";
        let out = input(msg, &[&helper, &tasker, &reviewer, &tasker], &[]).unwrap();
        let arr = out.as_array().unwrap();
        assert_eq!(
            arr[0]["text"],
            format!("[@Helper Bot](plugin://helper@righty) {msg}")
        );
        assert_eq!(arr.len(), 4);
        assert_eq!(
            arr[1],
            json!({"type": "mention", "name": "Helper Bot", "path": "plugin://helper@righty"})
        );
        assert_eq!(
            arr[2],
            json!({"type": "mention", "name": "Tasker", "path": "plugin://tasker@righty"})
        );
        assert_eq!(
            arr[3],
            json!({"type": "mention", "name": "Reviewer", "path": "plugin://reviewer@righty"})
        );
        assert!(has_righty_mention(&out));
    }

    #[test]
    fn quoted_plugin_links_stay_plain_text() {
        let text = "示例 [@Coder](plugin://coder@righty)";
        let inputs = input(text, &[], &[]).unwrap();
        let parts = queue_edit_parts(inputs.as_array().unwrap()).unwrap();
        assert_eq!(parts.edit_text, text);
        assert!(parts.edit_mentions.is_empty());
        assert!(!has_righty_mention(&inputs));
    }

    #[test]
    fn queued_edit_parts_handles_utf16_emoji_and_non_righty_prefix() {
        let raw = json!({
            "id": "q-multi",
            "clientUserMessageId": "cid-multi",
            "input": [
                {
                    "type": "text",
                    "text": "[@Doc](file:///tmp/doc.md) 🚀请 [@Tasker](plugin://tasker@righty) 和 [@Reviewer Bot](plugin://reviewer@righty) 一起看\n\n[附件：notes.txt](</tmp/s/uploads/aa-bb/0123456789abcdef0123456789abcdef/notes.txt>)",
                },
                {"type": "mention", "name": "Doc", "path": "file:///tmp/doc.md"},
                {"type": "mention", "name": "Tasker", "path": "plugin://tasker@righty"},
                {"type": "mention", "name": "Reviewer Bot", "path": "plugin://reviewer@righty"},
            ],
        });
        let q = queued(&raw);
        let edit_text = q["editText"].as_str().unwrap();
        assert_eq!(edit_text, "🚀请 @Tasker 和 @Reviewer Bot 一起看");
        let utf16: Vec<u16> = edit_text.encode_utf16().collect();
        let em = q["editMentions"].as_array().unwrap();
        assert_eq!(em.len(), 2);
        let slice = |m: &Value| {
            let start = m["start"].as_u64().unwrap() as usize;
            let len = m["token"].as_str().unwrap().encode_utf16().count();
            String::from_utf16(&utf16[start..start + len]).unwrap()
        };
        assert_eq!(em[0]["id"], "tasker");
        assert_eq!(slice(&em[0]), "@Tasker");
        assert_eq!(em[1]["id"], "reviewer");
        assert_eq!(slice(&em[1]), "@Reviewer Bot");
        assert_eq!(q["mentions"].as_array().unwrap().len(), 3);
        assert_eq!(q["revision"].as_str().unwrap().len(), 64);

        let parts = queue_edit_parts(raw["input"].as_array().unwrap()).unwrap();
        assert_eq!(parts.prefix, "[@Doc](file:///tmp/doc.md) ");
        assert!(parts.suffix.contains("notes.txt"));
    }

    #[test]
    fn queued_edit_parts_prepends_unplaced_righty_mentions() {
        let raw = json!({
            "id": "q-legacy",
            "input": [
                {"type": "text", "text": "帮我处理 [@Reviewer](plugin://reviewer@righty)"},
                {"type": "mention", "name": "Tasker", "path": "plugin://tasker@righty"},
                {"type": "mention", "name": "Reviewer", "path": "plugin://reviewer@righty"},
            ],
        });
        let q = queued(&raw);
        let edit_text = q["editText"].as_str().unwrap();
        assert_eq!(edit_text, "@Tasker 帮我处理 @Reviewer");
        let utf16: Vec<u16> = edit_text.encode_utf16().collect();
        let em = q["editMentions"].as_array().unwrap();
        assert_eq!(em.len(), 2);
        assert_eq!(em[0]["id"], "tasker");
        assert_eq!(em[0]["start"], 0);
        let s1 = em[1]["start"].as_u64().unwrap() as usize;
        let l1 = em[1]["token"].as_str().unwrap().encode_utf16().count();
        assert_eq!(
            String::from_utf16(&utf16[s1..s1 + l1]).unwrap(),
            "@Reviewer"
        );
    }

    #[test]
    fn edit_queue_input_respects_mention_boundaries() {
        let mut input = vec![
            json!({"type": "text", "text": "[@Doc](file:///tmp/doc.md) [@Task](plugin://task@righty) [@Reviewer](plugin://reviewer@righty)"}),
            json!({"type": "mention", "name": "Doc", "path": "file:///tmp/doc.md"}),
            json!({"type": "mention", "name": "Task", "path": "plugin://task@righty"}),
            json!({"type": "mention", "name": "Reviewer", "path": "plugin://reviewer@righty"}),
        ];
        edit_queue_input(
            &mut input,
            "[@Doc](file:///tmp/doc.md) ",
            "user@Taskforce.com 和 @Task!",
            "",
        );
        assert_eq!(
            input[0]["text"],
            "[@Doc](file:///tmp/doc.md) user@Taskforce.com 和 [@Task](plugin://task@righty)!"
        );
        assert!(input.iter().any(|i| i["path"] == "file:///tmp/doc.md"));
        assert!(input.iter().any(|i| i["path"] == "plugin://task@righty"));
        assert!(
            !input
                .iter()
                .any(|i| i["path"] == "plugin://reviewer@righty")
        );
    }

    #[test]
    fn normalizes_queued_edit_text_and_revision() {
        let raw = json!({
            "id": "q-1",
            "clientUserMessageId": "cid-1",
            "input": [{
                "type": "text",
                "text": "old\n\n[附件：doc.txt](</tmp/s/uploads/aa-bb/0123456789abcdef0123456789abcdef/doc.txt>)",
            }],
        });
        let q = queued(&raw);
        assert_eq!(q["editText"], "old");
        assert_eq!(q["revision"].as_str().unwrap().len(), 64);
        assert!(q["text"].as_str().unwrap().contains("📎 doc.txt"));
        assert!(!q.to_string().contains("/uploads/"));
    }

    #[test]
    fn normalizes_turn_and_unicode_truncation() {
        let raw = json!({
            "id": "turn-1",
            "status": "completed",
            "items": [{"id": "r1", "type": "reasoning", "summary": ["思考1", "思考2"]}],
        });
        let t = turn(&raw);
        assert_eq!(t["items"][0]["text"], "思考1\n思考2");

        let long_zh = "中文".repeat(600);
        let preview = stringify_preview(Some(&Value::String(long_zh)), 100);
        assert_eq!(preview.chars().count(), 101);
        assert!(preview.ends_with('…'));
    }
}
