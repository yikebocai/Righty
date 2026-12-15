use crate::*;
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ListToolsResult,
        PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
};

struct Server {
    cfg: PathBuf,
    key: String,
    start: PathBuf,
    tools: Vec<Tool>,
    prompt: Option<String>,
}
fn tools(key: &str, squad: Option<&Squad>) -> Result<Vec<Tool>> {
    let mut items: Vec<V> = serde_json::from_str(include_str!("../assets/tools.json"))?;
    items.retain(|t| {
        t["name"] == "run"
            || squad.is_some_and(|s| t["name"] != "check_draft" || !s.draft_only.is_empty())
    });
    items
        .into_iter()
        .map(|mut v| {
            v["name"] = json!(format!("{}_{}", get(&v, "name")?, key.replace('-', "_")));
            Ok(serde_json::from_value(v)?)
        })
        .collect()
}
pub fn handoff(cfg: &Path, project: &Path, cmd: &str, key: &str, body: V) -> Result<V> {
    Ok(
        json!({"status":"requires_host_execution","cwd":project,"argv":[update::executable()?,"--config",cfg,cmd,key],"stdin":body}),
    )
}
impl Server {
    async fn call(
        &self,
        params: CallToolRequestParams,
        ctx: &RequestContext<RoleServer>,
    ) -> Result<V> {
        update::schedule(&self.cfg);
        let _lease = update::activity()?;
        ensure!(
            self.tools.iter().any(|t| t.name == params.name),
            "unknown tool"
        );
        let suffix = self.key.replace('-', "_");
        let action = params
            .name
            .strip_suffix(&format!("_{suffix}"))
            .context("invalid tool")?;
        let args = V::Object(params.arguments.unwrap_or_default());
        let reg = Registry::load(&self.cfg)?;
        let path = if action == "assign" || action == "assign_parallel" {
            let s = runs::load(&self.cfg, &self.key, get(&args, "run_id")?)?;
            PathBuf::from(get(&s, "project")?)
        } else {
            PathBuf::from(get(&args, "cwd")?)
        };
        ensure!(
            path.is_absolute() && path.is_dir(),
            "pass the absolute path of a project directory"
        );
        let dir = path.canonicalize()?;
        // Codex advertises workspace roots on older MCP protocol revisions.
        #[allow(deprecated)]
        let roots = if ctx
            .peer
            .peer_info()
            .is_some_and(|i| i.capabilities.roots.is_some())
        {
            let list =
                tokio::time::timeout(std::time::Duration::from_secs(10), ctx.peer.list_roots())
                    .await??;
            list.roots
                .iter()
                .filter_map(|r| {
                    url::Url::parse(&r.uri)
                        .ok()?
                        .to_file_path()
                        .ok()?
                        .canonicalize()
                        .ok()
                })
                .collect()
        } else {
            vec![self.start.clone()]
        };
        ensure!(
            roots
                .iter()
                .any(|p| p.parent().is_some() && dir.starts_with(p)),
            "outside MCP project roots"
        );
        if let Some(s) = reg.squads.get(&self.key) {
            let mut result =
                runs::action(&self.cfg, &self.key, &reg, s, &dir, action, &args).await?;
            if matches!(action, "status" | "run") {
                let mut roster = json!({});
                for key in &s.members {
                    let b = reg.bot(key)?;
                    roster[key] = json!({"name":b.name,"role":b.instructions,"sandbox":b.sandbox});
                }
                result = merge(
                    result,
                    json!({
                        "leader":"current Codex session",
                        "system_prompt":s.prompt(&suffix),
                        "roster":roster,
                        "instructions":s.instructions,
                        "draft_only":s.draft_only,
                        "channels":s.channels,
                        "assignment_tool":format!("assign_{suffix}"),
                        "parallel_tool":format!("assign_parallel_{suffix}"),
                        "status_tool":format!("status_{suffix}")
                    }),
                );
            }
            Ok(result)
        } else {
            ensure!(action == "run", "role removed");
            let bot = reg.bot(&self.key)?;
            let task = get(&args, "task")?;
            let context = args["context"].as_str().unwrap_or("");
            if bot.sandbox.as_deref() == Some("read-only") {
                Ok(runner::run(&self.key, bot, &dir, task, context, Uuid::new_v4()).await)
            } else {
                let mut response = handoff(
                    &self.cfg,
                    &dir,
                    "run-write",
                    &self.key,
                    json!({"task":task,"context":context}),
                )?;
                response["bot"] = json!(self.key);
                Ok(response)
            }
        }
    }
}
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(rmcp::model::Implementation::new(
                format!("Righty / {}", self.key),
                VERSION,
            ));
        if let Some(p) = &self.prompt {
            info.with_instructions(p)
        } else {
            info
        }
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> std::result::Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools.clone()))
    }
    async fn call_tool(
        &self,
        req: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, ErrorData> {
        let r = tokio::select! {_ = ctx.ct.cancelled()=>Err(anyhow::anyhow!("cancelled")),v=self.call(req,&ctx)=>v};
        Ok(match r {
            Ok(obj) => CallToolResult::structured(obj),
            Err(e) => CallToolResult::structured_error(json!({"error":format!("{e:#}")})),
        }
        .into())
    }
}
pub async fn serve(cfg: PathBuf, key: String) -> Result<()> {
    let reg = Registry::load(&cfg)?;
    let s = reg.squads.get(&key);
    ensure!(s.is_some() || reg.bots.contains_key(&key), "unknown plugin");
    let service = Server {
        tools: tools(&key, s)?,
        prompt: s.map(|s| s.prompt(&key.replace('-', "_"))),
        cfg,
        key,
        start: env::current_dir()?,
    };
    let running = service.serve(rmcp::transport::stdio()).await?;
    let token = running.cancellation_token();
    tokio::select! {r=running.waiting()=>{r?;},_=signal()=>token.cancel()}
    Ok(())
}
