use super::*;

pub fn settings(v: &Value) -> Value {
    json!({"model":v["model"],"effort":v.get("effort").unwrap_or(&v["reasoningEffort"]),"serviceTier":v["serviceTier"]})
}
fn stale() -> Error {
    Error::new(409, "stale_turn", "当前轮次已变化，未插话。")
}
fn missing() -> Error {
    Error::new(409, "queue_changed", "排队消息已变化，请重新确认。")
}
fn unavailable() -> Error {
    Error::new(409, "thread_not_live", "当前没有可插话的实时回复")
}
fn bot_turn() -> Error {
    Error::new(
        400,
        "bot_requires_new_turn_or_queue",
        "引用机器人时无法插话，请直接发送。",
    )
}
fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn answers(q: &[Value], body: &Value) -> Result<Vec<String>> {
    let values = items(&body["answers"]);
    if q.is_empty() || values.len() != q.len() {
        return Err(Error::invalid("请回答所有问题。"));
    }
    q.iter()
        .zip(values)
        .map(|(q, a)| {
            let text = strval(a);
            if text.trim().is_empty() || text.chars().count() > 8000 {
                return Err(Error::invalid("回答为空或过长。"));
            }
            if q["other"] != true && !items(&q["options"]).iter().any(|o| o["label"] == text) {
                return Err(Error::invalid("请选择有效选项。"));
            }
            Ok(text.to_owned())
        })
        .collect()
}
pub fn approval_key(id: &Value) -> String {
    if id.is_string() {
        format!("s:{}", strval(id))
    } else {
        format!("i:{id}")
    }
}
pub struct Approval {
    pub public: Value,
    raw: Value,
    payloads: HashMap<String, Value>,
}
impl Approval {
    pub fn new(method: &str, id: &Value, p: &Value, epoch: u64) -> Option<Self> {
        let mut payloads = HashMap::new();
        let mut options = vec![];
        let mut qs = vec![];
        let mut add = |key: &str, label: &str, style: &str, payload: Value| {
            options.push(json!({"id":key,"label":label,"style":style}));
            payloads.insert(key.into(), payload);
        };
        let (kind, title) = match method {
            "item/tool/requestUserInput" => {
                for q in items(&p["questions"]) {
                    if strval(&q["id"]).is_empty() || strval(&q["question"]).trim().is_empty() {
                        return None;
                    }
                    let opts = items(&q["options"]);
                    qs.push(json!({"title":q["question"],"id":q["id"],"other":opts.is_empty()||q["isOther"]==true,"secret":q["isSecret"]==true,"options":opts}));
                }
                if qs.is_empty() || qs.len() > 32 {
                    return None;
                }
                ("question", "待回复")
            }
            "item/permissions/requestApproval" => {
                add(
                    "grant_turn",
                    "本轮允许",
                    "primary",
                    json!({"permissions":p["permissions"],"scope":"turn"}),
                );
                add(
                    "grant_session",
                    "本会话允许",
                    "secondary",
                    json!({"permissions":p["permissions"],"scope":"session"}),
                );
                add(
                    "deny",
                    "拒绝",
                    "danger",
                    json!({"permissions":{},"scope":"turn"}),
                );
                ("permissions", "额外权限审批")
            }
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                let file = method.starts_with("item/file");
                let default = if file {
                    json!(["accept", "acceptForSession", "decline", "cancel"])
                } else {
                    json!(["accept", "decline", "cancel"])
                };
                let choices = p["availableDecisions"]
                    .as_array()
                    .unwrap_or_else(|| default.as_array().unwrap());
                for (i, d) in choices.iter().enumerate() {
                    let payload = json!({"decision":d});
                    match strval(d) {
                        "accept" => add("accept", "允许一次", "primary", payload),
                        "acceptForSession" => {
                            add("accept_session", "本会话允许", "secondary", payload)
                        }
                        "decline" => add("decline", "拒绝", "danger", payload),
                        "cancel" => add("cancel", "拒绝并中断", "danger", payload),
                        _ if d.get("acceptWithExecpolicyAmendment").is_some() => add(
                            &format!("execpolicy_{i}"),
                            &format!("按规则长期允许 {}", d["acceptWithExecpolicyAmendment"]),
                            "secondary",
                            payload,
                        ),
                        _ if d.get("applyNetworkPolicyAmendment").is_some() => add(
                            &format!("netpolicy_{i}"),
                            &format!("网络策略 {}", d["applyNetworkPolicyAmendment"]),
                            "secondary",
                            payload,
                        ),
                        _ => {}
                    }
                }
                if file {
                    ("file_change", "文件修改审批")
                } else {
                    ("command", "命令执行审批")
                }
            }
            _ => return None,
        };
        let mut details = json!({});
        for k in [
            "permissions",
            "additionalPermissions",
            "networkApprovalContext",
        ] {
            if !p[k].is_null() {
                details[k] = p[k].clone()
            }
        }
        let public = json!({"requestId":approval_key(id),"threadId":p["threadId"],"turnId":p["turnId"],"itemId":p["itemId"],"method":method,"kind":kind,"title":title,"command":p["command"],"cwd":p["cwd"],"reason":p["reason"],"grantRoot":p["grantRoot"],
            "permissionsPreview":(details!=json!({})).then(||details.to_string()),"options":options,"questions":qs,"startedAtMs":p["startedAtMs"],"connectionEpoch":epoch,"responded":false});
        Some(Self {
            public,
            raw: id.clone(),
            payloads,
        })
    }
}
impl App {
    pub async fn respond(&self, tid: &str, key: &str, b: &Value) -> Result<Value> {
        if !self.loaded().await?.contains(tid) {
            return Err(unavailable());
        }
        let epoch = self.rpc.epoch();
        let (raw, payload) = {
            let mut st = self.state.lock().unwrap();
            let k = (tid.to_owned(), key.to_owned());
            if b["connectionEpoch"] != epoch {
                return Err(Error::new(
                    409,
                    "stale_connection_epoch",
                    "连接已重连，请等待服务端重放最新审批请求后再操作。",
                ));
            }
            let a = st.approvals.get(&k).ok_or_else(|| {
                Error::new(
                    409,
                    "approval_not_found",
                    "该审批请求已失效或已被其他端处理。",
                )
            })?;
            let payload = if a.public["kind"] == "question" {
                let qs = items(&a.public["questions"]);
                let mut map = json!({});
                for (q, answer) in qs.iter().zip(answers(qs, b)?) {
                    map[strval(&q["id"])] = json!({"answers":[answer]});
                }
                json!({"answers":map})
            } else {
                a.payloads
                    .get(strval(&b["optionId"]))
                    .cloned()
                    .ok_or_else(|| Error::invalid("无效的审批选项。"))?
            };
            (st.approvals.remove(&k).unwrap().raw, payload)
        };
        self.rpc.reply(raw, payload, epoch).await?;
        self.rpc.emit(
            tid,
            "approval_resolved",
            json!({"threadId":tid,"requestId":key,"handledByMobile":true}),
        );
        Ok(json!({"ok":true,"requestId":key,"optionId":b["optionId"]}))
    }
    pub async fn bots(&self, tid: Option<&str>) -> Vec<Value> {
        let fetch = |name, params| async move {
            tokio::time::timeout(Duration::from_secs(2), self.call(name, params))
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default()
        };
        let (catalog, mcp) = tokio::join!(fetch("plugin/installed", json!({})), async {
            if let Some(id) = tid {
                fetch(
                    "mcpServerStatus/list",
                    json!({"threadId":id,"limit":100,"detail":"toolsAndAuthOnly"}),
                )
                .await
            } else {
                Value::Null
            }
        });
        let read = |p: PathBuf| {
            std::fs::read_to_string(p)
                .ok()
                .and_then(|s| toml::from_str::<Value>(&s).ok())
                .unwrap_or_default()
        };
        let info = read(
            self.root
                .ancestors()
                .nth(4)
                .unwrap()
                .join(".config/righty/bots.toml"),
        );
        let mut plugins = vec![];
        if let Some(m) = items(&catalog["marketplaces"])
            .iter()
            .find(|m| m["name"] == "righty")
        {
            for p in items(&m["plugins"]) {
                if p["enabled"] == true && p["installed"] != false {
                    plugins.push(p.clone())
                }
            }
        } else {
            for (k, v) in read(self.home.join("config.toml"))["plugins"]
                .as_object()
                .into_iter()
                .flatten()
            {
                if let Some(id) = k.strip_suffix("@righty")
                    && v["enabled"] == true
                {
                    plugins.push(json!({"name":id}));
                }
            }
        }
        let mut bots = vec![];
        for p in plugins {
            let id = strval(&p["name"]);
            if id.is_empty() {
                continue;
            }
            let squad = info["squads"][id].is_object();
            let cfg = &info[if squad { "squads" } else { "bots" }][id];
            let server = format!("righty-{id}");
            let tools = items(&mcp["data"])
                .iter()
                .find(|v| v["name"] == server)
                .map(|v| {
                    if let Some(map) = v["tools"].as_object() {
                        map.keys().cloned().collect::<Vec<_>>()
                    } else {
                        items(&v["tools"])
                            .iter()
                            .map(|t| strval(&t["name"]).to_string())
                            .collect()
                    }
                })
                .unwrap_or_default();
            let name = p["interface"]["displayName"]
                .as_str()
                .or(cfg["name"].as_str())
                .unwrap_or(id);
            bots.push(json!({"id":id,"displayName":name,"description":p["interface"]["shortDescription"].as_str().or(p["description"].as_str()).unwrap_or(""),
                "pluginUri":format!("plugin://{id}@righty"),"serverName":server,"enabled":true,"kind":if squad{"squad"}else{"bot"},"model":cfg["model"],"provider":cfg["provider"],"tools":tools,"mcpReady":tid.map(|_|!tools.is_empty())}));
        }
        bots.sort_by(|a, b| strval(&a["id"]).cmp(strval(&b["id"])));
        bots
    }
    pub async fn models(&self, t: &Value) -> Result<Vec<Value>> {
        if t.is_null() && self.rules().dirs.is_empty() {
            return Err(Error::forbidden());
        }
        let mut params = json!({"limit":100});
        if t["modelProvider"].is_string() {
            params["modelProvider"] = t["modelProvider"].clone()
        }
        let r = self.call("model/list", params).await?;
        Ok(items(&r["data"]).iter().filter(|v|v["hidden"]!=true&&v["model"].is_string()).map(|v|json!({"id":v["model"],"name":v.get("displayName").unwrap_or(&v["model"]),"efforts":items(&v["supportedReasoningEfforts"]).iter().map(|e|&e["reasoningEffort"]).collect::<Vec<_>>(),"defaultEffort":v["defaultReasoningEffort"],"tiers":items(&v["serviceTiers"]),"default":v["isDefault"]==true})).collect())
    }
    async fn options(&self, t: &Value, b: &Value) -> Result<Value> {
        let valid = self.models(t).await?.iter().any(|m| {
            m["id"] == b["model"]
                && (items(&m["efforts"]).contains(&b["effort"])
                    || items(&m["efforts"]).is_empty() && b["effort"].is_null())
                && (b["serviceTier"].is_null()
                    || items(&m["tiers"])
                        .iter()
                        .any(|r| r["id"] == b["serviceTier"]))
        });
        if !valid {
            return Err(Error::new(
                400,
                "invalid_model_settings",
                "当前模型或选项不可用，请重新选择。",
            ));
        }
        Ok(json!({"model":b["model"],"effort":b["effort"],"serviceTier":b["serviceTier"]}))
    }
    async fn update(&self, t: &Value, b: &Value) -> Result<Value> {
        let tid = strval(&t["id"]);
        let s = self.options(t, b).await?;
        let mut p = s.clone();
        p["threadId"] = json!(tid);
        self.call("thread/settings/update", p).await?;
        self.state
            .lock()
            .unwrap()
            .settings
            .insert(tid.into(), s.clone());
        self.rpc.emit(tid, "settings_updated", s.clone());
        Ok(s)
    }
    async fn resolve_bots(&self, b: &Value) -> Result<Vec<Value>> {
        // Only explicit picks may become tool mentions. A pasted Markdown example
        // can contain a plugin URL without asking Codex to use that plugin.
        let ids = models::bot_ids(b)?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let catalog = self.bots(None).await;
        ids.into_iter()
            .map(|id| {
                catalog
                    .iter()
                    .find(|x| x["id"] == id)
                    .cloned()
                    .ok_or_else(|| Error::invalid("未找到已启用的 Righty Bot"))
            })
            .collect()
    }
    async fn input(&self, device: &str, b: &Value) -> Result<Value> {
        let files = media::files(self, device, b)?;
        let bots = self.resolve_bots(b).await?;
        let refs: Vec<&Value> = bots.iter().collect();
        models::input(strval(&b["text"]), &refs, &files)
    }
    pub async fn receipt(&self, device: &str, id: &str) -> Result<Value> {
        if id.trim().is_empty() || id.len() > 128 {
            return Err(Error::new(
                400,
                "invalid_message_id",
                "缺少有效的消息标识。",
            ));
        }
        let key = (device.to_string(), id.to_string());
        let status = self
            .state
            .lock()
            .unwrap()
            .receipts
            .get(&key)
            .map(|v| v.1.clone())
            .unwrap_or(json!({"status":"unknown"}));
        if let Some(tid) = status["threadId"].as_str() {
            self.meta(tid).await?;
        }
        Ok(status)
    }
    fn record(&self, key: &(String, String), v: Value) {
        let mut st = self.state.lock().unwrap();
        if st.receipts.len() >= 128
            && !st.receipts.contains_key(key)
            && let Some(k) = st
                .receipts
                .iter()
                .filter(|(_, (_, r))| r["status"] != "pending")
                .min_by_key(|(_, r)| r.0)
                .map(|(k, _)| k.clone())
        {
            st.receipts.remove(&k);
        }
        st.receipts.insert(key.clone(), ((now() * 1e6) as u64, v));
    }
    pub async fn create(&self, device: &str, b: &Value) -> Result<Value> {
        let cid = strval(&b["clientUserMessageId"]);
        if cid.trim().is_empty() || cid.len() > 128 {
            return Err(Error::invalid("缺少有效的消息标识。"));
        }
        let _guard = self.lock(&format!("create:{device}:{cid}")).await;
        let key = (device.to_string(), cid.to_string());
        let previous = self.receipt(device, cid).await?;
        if previous["status"] != "unknown" {
            return Ok(previous);
        }
        self.record(&key, json!({"status":"pending"}));
        let result = self.create_inner(device, b, &key).await;
        if let Err(mut e) = result {
            let mut st = self.state.lock().unwrap();
            if let Some((_, r)) = st.receipts.get(&key)
                && r["threadId"].is_string()
            {
                return Ok(r.clone());
            }
            st.receipts.remove(&key);
            e.extra["committed"] = json!(false);
            return Err(e);
        }
        result
    }
    async fn create_inner(&self, device: &str, b: &Value, key: &(String, String)) -> Result<Value> {
        let projects = self.projects(&self.rules().dirs).await;
        let target = projects
            .targets
            .into_iter()
            .find(|t| t["id"] == b["targetId"])
            .ok_or_else(Error::forbidden)?;
        let input = self.input(device, b).await?;
        let mut p = json!({"cwd":target["cwd"]});
        if target["pid"].is_string() {
            p["projectId"] = target["pid"].clone()
        }
        let mut start = json!({"clientUserMessageId":key.1,"input":input});
        if !b["settings"].is_null() {
            let opts = self.options(&Value::Null, &b["settings"]).await?;
            p["model"] = opts["model"].clone();
            p["serviceTier"] = json!(opts["serviceTier"].as_str().unwrap_or("default"));
            start
                .as_object_mut()
                .unwrap()
                .extend(opts.as_object().unwrap().clone());
        }
        let cwd = strval(&target["cwd"]);
        if !self.rules().dirs.iter().any(|s| s == cwd) || !self.device_active(device) {
            return Err(Error::forbidden());
        }
        let r = self.call("thread/start", p).await?;
        let t = &r["thread"];
        let tid = strval(&t["id"]);
        if tid.is_empty() || t["cwd"] != cwd || !self.rules().dirs.iter().any(|s| s == cwd) {
            return Err(Error::forbidden());
        }
        self.remember(t);
        self.record(key, json!({"threadId":tid,"status":"unconfirmed"}));
        {
            let mut state = self.state.lock().unwrap();
            state.joined.insert(tid.into());
            state.settings.insert(
                tid.into(),
                if b["settings"].is_object() {
                    settings(&start)
                } else {
                    settings(&r)
                },
            );
        }
        start["threadId"] = json!(tid);
        self.call("turn/start", start).await?;
        let res = json!({"threadId":tid,"status":"accepted"});
        self.record(key, res.clone());
        Ok(res)
    }
    pub async fn queue(&self, tid: &str) -> Result<Vec<Value>> {
        Ok(items(
            &self
                .call("thread/queue/list", json!({"threadId":tid}))
                .await?["data"],
        )
        .iter()
        .map(models::queued)
        .collect())
    }
    async fn queue_result(&self, tid: &str) -> Result<Value> {
        let q = self.queue(tid).await?;
        self.rpc
            .emit(tid, "queue_updated", json!({"threadId":tid,"queue":q}));
        Ok(json!({"ok":true,"queue":q}))
    }
    async fn add(&self, tid: &str, p: Value, why: &str) -> Result<Value> {
        let current = self.queue(tid).await?;
        if let Some(item) = current
            .iter()
            .find(|q| q["clientUserMessageId"] == p["clientUserMessageId"])
        {
            return Ok(
                json!({"ok":true,"duplicate":true,"queuedSubmission":item,"queue":current,"disposition":why}),
            );
        }
        let r = self.call("thread/queue/add", p).await?;
        let mut result = self
            .queue_result(tid)
            .await
            .unwrap_or_else(|_| json!({"ok":true}));
        result["disposition"] = json!(why);
        result["queuedSubmission"] = models::queued(&r["queuedSubmission"]);
        result["duplicate"] = json!(false);
        Ok(result)
    }
    async fn current(&self, tid: &str) -> Result<Option<String>> {
        let meta = self.meta(tid).await?;
        if meta["status"]["type"] != "active" {
            return Ok(None);
        }
        let r = self
            .call(
                "thread/turns/list",
                json!({"threadId":tid,"limit":1,"itemsView":"notLoaded","sortDirection":"desc"}),
            )
            .await?;
        let t = &r["data"][0];
        if t["status"] == "inProgress" && t["id"].is_string() {
            Ok(Some(strval(&t["id"]).into()))
        } else {
            Err(stale())
        }
    }
    async fn change(&self, tid: &str, sid: &str, op: &str, b: &Value) -> Result<Value> {
        let id = json!({"threadId":tid,"queuedSubmissionId":sid});
        if op == "withdraw" {
            if self.call("thread/queue/delete", id).await?["deleted"] != true {
                return Err(missing());
            }
            return self.queue_result(tid).await;
        }
        let q = self
            .call("thread/queue/list", json!({"threadId":tid}))
            .await?;
        let sub = items(&q["data"])
            .iter()
            .find(|q| q["id"] == sid)
            .ok_or_else(missing)?;
        let entry = models::queued(sub);
        if entry["revision"] != b["revision"] || items(&sub["input"]).is_empty() {
            return Err(missing());
        }
        let mut input = sub["input"].clone();
        if op == "edit" {
            let parts = models::queue_edit_parts(items(&input)).ok_or_else(missing)?;
            let text = strval(&b["text"]).trim();
            if text.is_empty() {
                return Err(Error::invalid("请填写可编辑的消息正文。"));
            }
            let explicit_bots = b.get("botIds").is_some_and(|v| !v.is_null())
                || b["botId"].as_str().is_some_and(|s| !s.is_empty());
            let updated_input = if explicit_bots {
                let bots = self.resolve_bots(b).await?;
                let refs: Vec<&Value> = bots.iter().collect();
                let (rebuilt_text, righty_mentions) =
                    models::format_text_and_mentions(text, &refs)?;
                let final_text = format!("{}{rebuilt_text}{}", parts.prefix, parts.suffix);
                let mut rebuilt = Vec::new();
                let mut inserted = false;
                for item in input.as_array().into_iter().flatten() {
                    if models::is_righty_mention_entry(item) {
                        continue;
                    }
                    if item["type"] == "text" && !inserted {
                        let mut updated = item.clone();
                        updated["text"] = json!(final_text);
                        rebuilt.push(updated);
                        rebuilt.extend(righty_mentions.clone());
                        inserted = true;
                    } else {
                        rebuilt.push(item.clone());
                    }
                }
                Value::Array(rebuilt)
            } else {
                models::edit_queue_input(
                    input.as_array_mut().unwrap(),
                    &parts.prefix,
                    text,
                    &parts.suffix,
                );
                input
            };
            let mut p = id;
            p["input"] = updated_input;
            self.call("thread/queue/update", p).await?;
            return self.queue_result(tid).await;
        }
        if op != "steer" {
            return Err(Error::invalid("无效操作"));
        }
        if items(&entry["mentions"])
            .iter()
            .any(|m| m["isRighty"] == true)
        {
            return Err(bot_turn());
        }
        if !self.loaded().await?.contains(tid) {
            return Err(unavailable());
        }
        self.join(tid).await?;
        let expected = self.current(tid).await?.ok_or_else(stale)?;
        if b["expectedTurnId"] != expected {
            return Err(stale());
        }
        let cid = entry["clientUserMessageId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(uuid);
        let mut payload = json!({"threadId":tid,"input":input,"clientUserMessageId":cid});
        if !sub["responsesapiClientMetadata"].is_null() {
            payload["responsesapiClientMetadata"] = sub["responsesapiClientMetadata"].clone()
        }
        let epoch = self.rpc.epoch();
        if self.call("thread/queue/delete", id).await?["deleted"] != true {
            return Err(missing());
        }
        let unknown = || Error::new(503, "steer_unknown", "插话结果未确认，请先核对会话。");
        if epoch != self.rpc.epoch() {
            return Err(unknown());
        }
        let mut steer = payload.clone();
        steer["expectedTurnId"] = json!(expected);
        if let Err(e) = self.call("turn/steer", steer).await {
            if epoch != self.rpc.epoch() || e.code != "codex_rpc_error" {
                return Err(unknown());
            }
            self.call("thread/queue/add", payload)
                .await
                .map_err(|_| unknown())?;
            return Err(Error::new(
                409,
                "steer_requeued",
                "当前回复未接收插话，已重新提交到队列。",
            ));
        }
        self.queue_result(tid).await
    }
    async fn answer(&self, tid: &str, b: &Value) -> Result<Value> {
        let id = strval(&b["itemId"]);
        let turn = strval(&b["turnId"]);
        let closed = || Error::new(409, "question_closed", "问题已回答或已失效。");
        if id.is_empty() || turn.is_empty() {
            return Err(closed());
        }
        let key = (tid.into(), id.into());
        if self
            .state
            .lock()
            .unwrap()
            .answered
            .get(&key)
            .is_some_and(|v| *v > now())
        {
            return Err(closed());
        }
        let mut before = None;
        let mut question = None;
        for _ in 0..128 {
            let (turns, older) = self.page(tid, before.as_deref()).await?;
            for t in turns.iter().rev() {
                for i in items(&t["items"]).iter().rev() {
                    if i["type"] == "userMessage"
                        && models::reply_ids(strval(&i["text"])).contains(id)
                    {
                        return Err(closed());
                    }
                    if t["id"] == turn
                        && i["id"] == id
                        && i["type"] == "agentMessage"
                        && i["answered"] != true
                    {
                        question = Some(i["questions"].clone());
                        break;
                    }
                }
                if question.is_some() {
                    break;
                }
            }
            if question.is_some() || older.is_null() {
                break;
            }
            before = older.as_str().map(str::to_owned);
        }
        let qs = question.ok_or_else(closed)?;
        let values = answers(items(&qs), b)?;
        if self
            .queue(tid)
            .await?
            .iter()
            .any(|q| models::reply_ids(strval(&q["text"])).contains(id))
        {
            return Err(closed());
        }
        let replies=items(&qs).iter().zip(values).enumerate().map(|(n,(q,v))|json!({"questionItemId":json!(["request_user_input_async",id,n]).to_string(),"question":q["title"],"answer":v})).collect::<Vec<_>>();
        let text = format!(
            "<send_user_message_question_reply>\n{}\n</send_user_message_question_reply>",
            json!(replies).to_string().replace('<', "\\u003c")
        );
        Ok(json!({"text":text,"expectedTurnId":b["expectedTurnId"]}))
    }
    pub async fn write(
        &self,
        device: &str,
        tid: &str,
        op: &str,
        sid: &str,
        mut body: Value,
    ) -> Result<Value> {
        let _guard = self.lock(&format!("write:{tid}")).await;
        let (t, loaded) = tokio::try_join!(self.meta(tid), self.loaded())?;
        let live = loaded.contains(tid);
        if !self.device_active(device) {
            return Err(Error::forbidden());
        }
        if !live {
            let mut st = self.state.lock().unwrap();
            st.joined.remove(tid);
            st.active.remove(tid);
            st.settings.remove(tid);
        }
        if !sid.is_empty() {
            return self.change(tid, sid, op, &body).await;
        }
        if op == "model" {
            if !live {
                return Err(unavailable());
            }
            return self.update(&t, &body).await;
        }
        let mut operation = op;
        let mut answer_key = None;
        if op == "answers" {
            answer_key = Some((tid.to_string(), strval(&body["itemId"]).to_string()));
            operation =
                if body["expectedTurnId"].is_string() && body["expectedTurnId"] == body["turnId"] {
                    "steer"
                } else {
                    "continue"
                };
            body = self.answer(tid, &body).await?;
        }
        if !live && !matches!(operation, "continue" | "queue") {
            return Err(unavailable());
        }
        if operation == "interrupt" {
            let turn = self.current(tid).await?.ok_or_else(stale)?;
            if body["expectedTurnId"] != turn {
                return Err(stale());
            }
            self.call("turn/interrupt", json!({"threadId":tid,"turnId":turn}))
                .await?;
            return Ok(json!({"ok":true,"turnId":turn}));
        }
        let input = self.input(device, &body).await?;
        if operation == "steer" && models::has_righty_mention(&input) {
            return Err(bot_turn());
        }
        let cid = body["clientUserMessageId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(uuid);
        let mut p = json!({"threadId":tid,"input":input,"clientUserMessageId":cid});
        if operation == "queue" {
            return self
                .add(tid, p, if live { "busy" } else { "desktop" })
                .await;
        }
        if !live && !self.queue(tid).await?.is_empty() {
            // Queue in order before explicit resume can consume an older entry.
            let mut result = self.add(tid, p, "desktop").await?;
            if self.join(tid).await.is_ok() {
                result["disposition"] = json!("busy");
                result["queue"] = json!(self.queue(tid).await.unwrap_or_default());
            }
            return Ok(result);
        }
        if let Err(e) = self.join(tid).await {
            if operation == "continue" && e.message.contains("active writer") {
                return self.add(tid, p, "desktop").await;
            }
            return Err(e);
        }
        let active = self.current(tid).await?;
        let result = if operation == "steer" {
            let current = active.ok_or_else(stale)?;
            if body["expectedTurnId"] != current {
                return Err(stale());
            }
            p["expectedTurnId"] = json!(current);
            self.call("turn/steer", p).await?;
            json!({"ok":true,"turnId":current,"disposition":"steered"})
        } else {
            if active.is_some() {
                if operation == "continue" {
                    return self.add(tid, p, "busy").await;
                }
                return Err(Error::new(
                    409,
                    "turn_active",
                    "当前正在回复，请重新发送或插话。",
                ));
            }
            if operation == "continue" && body["settings"].is_object() {
                self.update(&t, &body["settings"]).await?;
            }
            let r = self.call("turn/start", p).await?;
            let bot_ids: Vec<String> = input
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(models::righty_mention_bot_id)
                .collect();
            let first_bot = body["botId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| bot_ids.first().map(String::as_str));
            json!({"ok":true,"turn":models::turn(&r["turn"]),"bot":first_bot,"bots":bot_ids,"disposition":"started"})
        };
        if let Some(key) = answer_key {
            let mut state = self.state.lock().unwrap();
            state.answered.retain(|_, t| *t > now());
            state.answered.insert(key, now() + 60.);
        }
        Ok(result)
    }
}
